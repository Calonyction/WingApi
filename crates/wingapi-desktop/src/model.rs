//! 编辑草稿与执行结果分开保存。切换标签不会改变正在执行的请求。
use cpui::Waker;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use wingapi_app::{Cancel, Output};
use wingapi_domain::{ECHO, LARGE, PAGE, PROFILE, Request, STREAM};

pub const DEMOS: [(&str, &str); 6] = [
    ("版本列表", PAGE),
    ("图书信息", PROFILE),
    ("参数回显", ECHO),
    ("实时事件流", STREAM),
    ("大响应 · 100 MiB", LARGE),
    ("万行参数表", ECHO),
];

#[derive(Debug)]
pub struct Param {
    pub id: usize,
    pub enabled: bool,
    pub key: String,
    pub value: String,
}

impl Param {
    fn new(id: usize, key: &str, value: &str, enabled: bool) -> Self {
        Self {
            id,
            enabled,
            key: key.to_string(),
            value: value.to_string(),
        }
    }
}

enum Update {
    Progress(Output),
    Finished(Result<Output, String>),
}

struct Task {
    cancel: Option<Cancel>,
    rx: Receiver<Update>,
}

#[derive(Default)]
pub struct GridSelection {
    pub field: Option<cpui::Id>,
    pub range: std::ops::Range<usize>,
    pub hidden: bool,
}

pub struct Draft {
    pub selection: GridSelection,
    sample: Option<String>,
    pub name: String,
    pub path: String,
    pub rows: Vec<Param>,
    next_id: usize,
    pub preview: bool,
    pub details: bool,
    pub response: Option<Output>,
    pub failure: Option<String>,
    pub sent: Option<Request>,
    pub stale: bool,
    pub generation: usize,
    task: Option<Task>,
}

impl Draft {
    pub fn new(name: &str, path: &str) -> Self {
        let rows = match path {
            PAGE | PROFILE => vec![
                Param::new(0, "libraryId", "10001", true),
                Param::new(1, "locale", "zh-CN", true),
                Param::new(2, "binding", "Art", false),
            ],
            ECHO => vec![Param::new(0, "message", "你好，WingApi", true)],
            _ => vec![],
        };
        Self {
            selection: GridSelection::default(),
            sample: None,
            name: name.into(),
            path: path.into(),
            next_id: rows.len(),
            rows,
            preview: false,
            details: false,
            response: None,
            failure: None,
            sent: None,
            stale: false,
            generation: 0,
            task: None,
        }
    }

    pub fn add_param(&mut self) {
        self.rows.push(Param::new(self.next_id, "", "", true));
        self.next_id += 1;
    }

    // 仅进入压力样本时创建，不让启动和普通请求承担万行表格的开销。
    pub fn load_grid(&mut self) {
        if self.next_id != 1 {
            return;
        }
        for i in 1..10_000 {
            self.rows.push(Param::new(
                i,
                &format!("param_{i:04}"),
                &i.to_string(),
                false,
            ));
        }
        self.next_id = self.rows.len();
    }

    pub fn request(&self) -> Request {
        let mut req = Request::new(&self.path);
        req.params = self
            .rows
            .iter()
            .filter(|r| r.enabled)
            .map(|r| (r.key.clone(), r.value.clone()))
            .collect();
        req
    }
    // 滚动、悬停和动画帧复用示例，只有编辑后才重新读取整表。
    pub fn sample(&mut self) -> &str {
        if self.sample.is_none() || self.stale {
            let request = self.request();
            let mut text = wingapi_app::preview(&request)
                .map(|_| wingapi_app::example(&request))
                .unwrap_or_else(|error| error);
            if text.len() > wingapi_domain::PREVIEW_LIMIT {
                text.truncate(text.floor_char_boundary(wingapi_domain::PREVIEW_LIMIT));
                text.push('…');
            }
            self.sample = Some(text);
            self.stale = false;
        }
        self.sample.as_deref().unwrap_or_default()
    }

    pub fn running(&self) -> bool {
        self.task.is_some()
    }
    pub fn cancel(&mut self) {
        if let Some(cancel) = self.task.as_mut().and_then(|t| t.cancel.take()) {
            cancel.stop();
        }
    }

    pub fn send(&mut self, wake: Waker) {
        if self.running() {
            return;
        }
        let req = self.request();
        self.response = None;
        self.failure = None;
        self.sent = None;
        self.stale = false;
        self.generation += 1;
        if let Err(reason) = req.validate() {
            self.failure = Some(reason);
            return;
        }
        let (tx, rx) = mpsc::sync_channel(2);
        let (cancel, token) = wingapi_app::cancellation();
        self.sent = Some(req.clone());
        let start = std::thread::Builder::new()
            .name("wingapi-loopback".into())
            .spawn(move || {
                let result = wingapi_app::execute(&req, token, |out| {
                    if tx.try_send(Update::Progress(out.clone())).is_ok() {
                        wake.wake();
                    }
                });
                if tx.send(Update::Finished(result)).is_ok() {
                    wake.wake();
                }
            });
        match start {
            Ok(_) => {
                self.task = Some(Task {
                    cancel: Some(cancel),
                    rx,
                })
            }
            Err(e) => self.failure = Some(e.to_string()),
        }
    }

    pub fn poll(&mut self) {
        while let Some(task) = &self.task {
            match task.rx.try_recv() {
                Ok(Update::Progress(out)) => self.response = Some(out),
                Ok(Update::Finished(result)) => {
                    match result {
                        Ok(out) => self.response = Some(out),
                        Err(e) => self.failure = Some(e),
                    }
                    self.task = None;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.failure = Some("测试任务意外退出".into());
                    self.task = None;
                }
            }
        }
    }
}

pub struct Project {
    pub name: &'static str,
    pub docs: Vec<Draft>,
    pub tabs: Vec<usize>,
    pub active: Option<usize>,
    pub recent: Vec<usize>,
    pub query: String,
    pub expanded: [bool; 3],
    pub builtins: usize,
}

impl Project {
    pub fn new(demo: bool) -> Self {
        let docs = if demo {
            DEMOS.iter().map(|(n, p)| Draft::new(n, p)).collect()
        } else {
            Vec::new()
        };
        Self {
            name: if demo { "图书服务" } else { "空白项目" },
            builtins: docs.len(),
            docs,
            tabs: if demo { vec![0, 1] } else { vec![] },
            active: demo.then_some(0),
            recent: Vec::new(),
            query: String::new(),
            expanded: [true; 3],
        }
    }

    pub fn open(&mut self, id: usize) {
        if id == 5 && id < self.builtins {
            self.docs[id].load_grid()
        }
        if !self.tabs.contains(&id) {
            self.tabs.push(id);
        }
        self.active = Some(id);
    }

    pub fn close(&mut self, id: usize) {
        if let Some(pos) = self.tabs.iter().position(|i| *i == id) {
            self.docs[id].cancel();
            self.tabs.remove(pos);
            if self.active == Some(id) {
                self.active = self.tabs.get(pos).or_else(|| self.tabs.last()).copied();
            }
        }
    }

    pub fn scratch(&mut self) {
        let id = self.docs.len();
        self.docs.push(Draft::new(
            &format!("未命名 {}", id - self.builtins + 1),
            ECHO,
        ));
        self.expanded[2] = true;
        self.query.clear();
        self.open(id);
    }

    pub fn run_active(&mut self, waker: Waker) {
        if let Some(id) = self.active {
            let doc = &mut self.docs[id];
            if doc.running() {
                doc.cancel();
                return;
            }
            doc.send(waker);
            if doc.running() {
                self.recent.retain(|i| *i != id);
                self.recent.insert(0, id);
            }
        }
    }
}
