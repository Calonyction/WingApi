use super::*;
use std::time::Duration;
use wingapi_app::protocols::{
    native::Network,
    reflection::{Discovery, MethodDescriptor, V1, discover},
};

#[derive(Default)]
pub(super) struct Picker {
    task: Option<tokio::task::JoinHandle<()>>,
    rx: Option<Receiver<Result<Discovery>>>,
    services: Vec<String>,
    path: String,
    service: String,
    methods: Vec<MethodDescriptor>,
    pub method: Option<MethodDescriptor>,
}
impl Drop for Picker {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Picker {
    pub fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.rx = None;
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        url: &mut String,
        metadata: &str,
        network: impl FnOnce() -> Result<Network>,
    ) -> Option<Result<MethodDescriptor>> {
        if let Some(rx) = &self.rx {
            let result = match rx.try_recv() {
                Ok(data) => data,
                Err(TryRecvError::Empty) => {
                    ui.spinner().size(16);
                    return None;
                }
                Err(_) => Err(tr("后台请求中断").into()),
            };
            self.stop();
            match result {
                Err(e) => return Some(Err(e)),
                Ok(Discovery::Services(names, path)) => {
                    self.services = names;
                    self.path = path;
                    self.methods.clear();
                    self.service.clear();
                }
                Ok(Discovery::Methods(name, list)) => {
                    self.service = name;
                    self.methods = list;
                }
            }
        }
        let mut fetch = ui.button(tr("发现服务")).small().clicked();
        let mut name = None;
        if !self.services.is_empty() {
            let label = if self.service.is_empty() {
                tr("选择服务")
            } else {
                self.service.rsplit('.').next().unwrap()
            };
            let b = ui.button(label).small().icon_end(I::ChevronDown).response();
            ui.dropdown_menu(&b).children(|ui| {
                for s in &self.services {
                    if ui.menu_item(s).clicked() {
                        fetch = true;
                        name = Some(s.clone())
                    }
                }
            });
        }
        if fetch {
            let net = match network() {
                Ok(n) => n,
                Err(e) => return Some(Err(e)),
            };
            let rt = match wingapi_app::http_runtime() {
                Ok(rt) => rt,
                Err(e) => return Some(Err(e)),
            };
            let path = if name.is_some() {
                self.path.clone()
            } else {
                V1.into()
            };
            let (raw, meta, wake) = (url.clone(), metadata.to_owned(), ui.waker());
            let (tx, rx) = mpsc::channel();
            self.rx = Some(rx);
            self.task = Some(rt.spawn(async move {
                let result = tokio::time::timeout(
                    Duration::from_secs(20),
                    discover(&raw, &meta, &net, &path, name),
                )
                .await
                .unwrap_or_else(|_| Err("反射查询超时".into()));
                if tx.send(result).is_ok() {
                    wake.wake();
                }
            }));
        }
        let mut selected = None;
        if !self.methods.is_empty() {
            let b = ui
                .button(tr("选择方法"))
                .small()
                .icon_end(I::ChevronDown)
                .response();
            ui.dropdown_menu(&b).children(|ui| {
                for m in &self.methods {
                    if ui.menu_item(m.name()).clicked() {
                        let begin = url.find("://").map_or(0, |i| i + 3);
                        if let Some(i) = url[begin..].find('/') {
                            url.truncate(begin + i);
                        }
                        url.push_str(&format!("/{}/{}", self.service, m.name()));
                        self.method = Some(m.clone());
                        selected = Some(Ok(m.clone()));
                    }
                }
            });
        }
        selected
    }
}
