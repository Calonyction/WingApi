//! 仅在打开面板后创建会话。列表缓存轻量引用，切换记录时才格式化详情。
use super::*;
use wingapi_app::capture::{self as core, Entry, Log, Mode, Server};

#[derive(Default)]
pub(super) struct Panel {
    log: Log,
    recording: bool,
    server: Option<Server>,
    mode: usize,
    upstream: String,
    ip: String,
    tls: bool,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    guide: bool,
    query: String,
    filter: String,
    cache: (u64, usize, String),
    rows: Vec<Arc<Entry>>,
    selected: u64,
    hold_event: bool,
    pinned: Option<Arc<Entry>>,
    tab: usize,
    display: (u64, u64, usize, String),
    message: String,
    loading: Option<Receiver<Result<(Log, usize)>>>,
    starting: Option<Receiver<Result<Server>>>,
    action: Option<Action>,
    export: Vec<Arc<Entry>>,
    saving: Option<Receiver<Result<()>>>,
}
enum Action {
    Draft(Box<Item>, bool),
    Batch(Vec<Arc<Entry>>),
}
impl Panel {
    pub(super) fn active(&self) -> bool {
        self.recording || self.server.is_some() || self.starting.is_some()
    }
    fn start(&mut self, wake: Waker) -> Result<()> {
        if self.mode == 0 {
            self.recording = true;
            return Ok(());
        }
        let mode = match self.mode {
            2 => Mode::Browser,
            3 => {
                let ip: std::net::Ipv4Addr = self
                    .ip
                    .trim()
                    .parse()
                    .map_err(|_| tr("请填写手机的 Wi-Fi IPv4"))?;
                if !ip.is_private() {
                    return Err(tr("请填写手机的 Wi-Fi IPv4").into());
                }
                Mode::Forward(ip)
            }
            4 => Mode::Forward(std::net::Ipv4Addr::LOCALHOST),
            _ => Mode::Local,
        };
        let files = if self.tls && self.mode == 1 {
            Some(
                self.cert
                    .clone()
                    .zip(self.key.clone())
                    .ok_or("请选择服务证书和私钥")?,
            )
        } else {
            None
        };
        let upstream = self.upstream.clone();
        let log = self.log.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let identity = files.as_ref().map(|(c, k)| (c.as_path(), k.as_path()));
            let _ = tx.send(core::start(log, &upstream, 0, mode, identity));
            wake.wake();
        });
        self.starting = Some(rx);
        Ok(())
    }
    fn poll(&mut self, ui: &mut Ui<'_>, visible: bool) {
        if let Some(outcome) = ui.file_dialog_outcome("capture-export") {
            let rows = std::mem::take(&mut self.export);
            if let cpui::FileDialogOutcome::Chosen(paths) = outcome
                && let Some(path) = paths.first().cloned()
            {
                let (tx, rx) = mpsc::channel();
                self.saving = Some(rx);
                let wake = ui.waker();
                std::thread::spawn(move || {
                    let _ = tx.send(core::har::save(&path, &rows));
                    wake.wake();
                });
            }
        }
        if let Some(rx) = &self.saving {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.saving = None;
                    self.message = match result {
                        Ok(Ok(())) => tr("已导出 HAR").into(),
                        Ok(Err(e)) => e,
                        Err(_) => tr("保存任务中断").into(),
                    };
                }
            }
        }
        if let Some(rx) = &self.starting {
            match rx.try_recv() {
                Ok(Ok(s)) => {
                    self.server = Some(s);
                    self.starting = None;
                }
                Err(TryRecvError::Empty) => {}
                other => {
                    self.starting = None;
                    self.message = other
                        .ok()
                        .and_then(Result::err)
                        .unwrap_or_else(|| tr("启动失败").into());
                }
            }
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(Ok((other, skipped))) => {
                    let (_, n, dropped) = other.stats();
                    let skipped = skipped + dropped;
                    self.log.append(other);
                    self.guide = false;
                    self.message = translated!(
                        "已导入 {n} 条，跳过 {skipped} 条",
                        "Imported {n}, skipped {skipped}"
                    );
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {}
                other => {
                    self.loading = None;
                    self.message = other
                        .ok()
                        .and_then(Result::err)
                        .unwrap_or_else(|| tr("导入失败").into());
                }
            }
        }
        if !visible {
            return;
        }
        if let Some([dir]) = ui.file_dialog_result("capture-browser") {
            self.message = match core::browser_files(dir) {
                Ok(folder) => translated!(
                    "在浏览器扩展页加载已解压的扩展 · {}",
                    "Load unpacked extension · {}",
                    folder.display()
                ),
                Err(e) => e,
            };
        }
        let path = ui
            .file_dialog_result("capture-har")
            .and_then(|files| files.first())
            .cloned()
            .or_else(|| {
                ui.dropped_files()
                    .iter()
                    .find(|f| f.extension().is_some_and(|s| s.eq_ignore_ascii_case("har")))
                    .cloned()
            });
        if let Some(path) = path
            && self.loading.is_none()
        {
            let (tx, rx) = mpsc::channel();
            self.loading = Some(rx);
            let wake = ui.waker();
            std::thread::spawn(move || {
                let _ = tx.send(read_text(&path).and_then(|s| core::har::read(&s)));
                wake.wake();
            });
        }
    }
    fn controls(&mut self, ui: &mut Ui<'_>, view: &mut CaptureView, manage: &mut bool) {
        let width = ui.available_width();
        let compact = width < if english() { 850. } else { 700. };
        let tiny = width < if english() { 630. } else { 490. };
        let modes = [
            "WingApi",
            tr("本机转发"),
            tr("浏览器"),
            tr("手机"),
            tr("桌面代理"),
        ];
        let active = self.active();
        ui.row()
            .w_fill()
            .h(32)
            .gap(5)
            .items_center()
            .children(|ui| {
                if !active {
                    editor::tabs(
                        ui,
                        &mut self.mode,
                        &modes,
                        if tiny {
                            0
                        } else if compact {
                            2
                        } else {
                            modes.len()
                        },
                    );
                } else {
                    let color = blue(ui.theme());
                    ui.text(modes[self.mode]).font_semibold().text_color(color);
                    if self.starting.is_some() {
                        ui.spinner().size(16);
                    } else if let Some(s) = &self.server {
                        ui.text(&s.upstream).w_fill().truncate().muted();
                    }
                }
                ui.spacer();
                if tool(ui, I::Gear, tr("管理扩展")) {
                    *manage = true;
                }
                let split = ui
                    .button(tr("底部分屏"))
                    .small()
                    .ghost()
                    .icon(I::PanelBottom)
                    .tooltip(tr("底部分屏"));
                if (if compact { split.icon_only() } else { split }).clicked() {
                    *view = CaptureView::Split;
                }
                if !self.guide && self.log.stats().1 > 0 {
                    let guide = ui
                        .button(tr("抓包指南"))
                        .small()
                        .ghost()
                        .icon(I::Help)
                        .tooltip(tr("抓包指南"));
                    if (if compact { guide.icon_only() } else { guide }).clicked() {
                        self.guide = true;
                    }
                }
                let import = ui
                    .button(tr("导入 HAR"))
                    .small()
                    .ghost()
                    .disabled(self.loading.is_some());
                if (if tiny {
                    import.icon(I::FileText).icon_only().tooltip(tr("导入 HAR"))
                } else {
                    import
                })
                .clicked()
                {
                    ui.show_file_dialog(
                        "capture-har",
                        FileDialog::open_file().filter("HAR", &["har", "json"]),
                    );
                }
                if active {
                    if ui.button(tr("停止抓包")).small().clicked() {
                        self.stop();
                    }
                } else if ui.button(tr("开始抓包")).small().primary().clicked() {
                    self.guide = false;
                    self.message = self.start(ui.waker()).err().unwrap_or_default();
                }
            });
        if let Some(s) = &self.server {
            ui.row()
                .w_fill()
                .h(30)
                .gap(6)
                .items_center()
                .children(|ui| {
                    if self.mode >= 3
                        && let Some((host, port)) =
                            s.url.trim_start_matches("http://").rsplit_once(':')
                    {
                        ui.text(tr("代理服务器")).text_sm().muted();
                        ui.text(host).mono().selectable().font_semibold();
                        ui.text(tr("端口")).text_sm().muted();
                        ui.text(port).mono().selectable().font_semibold();
                        ui.spacer();
                        if ui.button(tr("复制地址")).small().clicked() {
                            ui.copy_text(&format!("{host}:{port}"));
                        }
                        return;
                    }
                    ui.text(if self.mode == 2 {
                        tr("粘贴到 DevTools → WingApi")
                    } else {
                        tr("测试 API 地址")
                    })
                    .text_sm()
                    .muted();
                    ui.text(&s.url)
                        .mono()
                        .text_sm()
                        .selectable()
                        .w_fill()
                        .truncate();
                    if ui.button(tr("复制地址")).small().clicked() {
                        ui.copy_text(&s.url);
                    }
                });
        } else if !active && self.mode != 0 {
            ui.row()
                .w_fill()
                .h(32)
                .gap(8)
                .items_center()
                .children(|ui| {
                    ui.text_input(&mut self.upstream)
                        .small()
                        .placeholder("https://api.example.com")
                        .aria_label(tr("上游来源"))
                        .w_fill();
                    if self.mode == 3 {
                        ui.text_input(&mut self.ip)
                            .small()
                            .placeholder(tr("手机 Wi-Fi IP"))
                            .aria_label(tr("手机 Wi-Fi IP"))
                            .w(152);
                    }
                    if self.mode == 2 {
                        if ui.button(tr("导出浏览器扩展")).small().clicked() {
                            ui.show_file_dialog("capture-browser", FileDialog::open_folder())
                        }
                    } else if self.mode == 1 {
                        ui.checkbox(&mut self.tls, tr("HTTPS 入口"));
                    }
                });
            if self.tls && self.mode == 1 {
                certs::file(ui, "capture-cert", tr("服务证书"), &mut self.cert, "PEM");
                certs::file(ui, "capture-key", tr("服务私钥"), &mut self.key, "PEM");
            }
        }
        if self.loading.is_some() {
            ui.spinner().size(16);
        } else if !self.message.is_empty() {
            ui.text(&self.message)
                .w_fill()
                .text_sm()
                .selectable()
                .truncate()
                .tooltip(&self.message);
        } else if self.mode >= 3 {
            ui.text(if self.server.is_some() {
                tr("仅放行指定服务，其他请求会被拒绝。结束前请先恢复原代理。")
            } else {
                tr("正向代理 · HTTP 可查看消息，HTTPS 仅显示隧道连接。")
            })
            .text_sm()
            .muted()
            .w_fill();
        }
    }
    fn stop(&mut self) {
        self.log.stop_writers();
        self.recording = false;
        self.server = None;
        self.starting = None;
        self.message.clear();
    }

    fn refresh(&mut self, count: usize, last: u64) {
        if self.cache.2 != self.query {
            self.cache.2.clone_from(&self.query);
            self.filter = self.query.trim().to_lowercase();
            if !self.filter.is_ascii() {
                self.filter = self
                    .filter
                    .split_whitespace()
                    .map(|part| match part {
                        "本机" => "live",
                        "手机" => "mobile",
                        "代理" => "proxy",
                        "浏览器" => "browser",
                        _ => part,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            self.rows.clear();
            self.hold_event = false;
            self.cache.0 = 0;
        }
        if self.cache.0 != last || self.cache.1 != count {
            self.cache.0 = self
                .log
                .refresh_rows(self.cache.0, &self.filter, &mut self.rows);
            self.cache.1 = count;
            if let Ok(i) = self.rows.binary_search_by_key(&self.selected, |e| e.id) {
                if !self.hold_event
                    && let Some(event) = &self.rows[i].event
                    && let Some(latest) = self.rows[i + 1..].iter().rev().find(|e| {
                        e.event
                            .as_ref()
                            .is_some_and(|other| other.stream == event.stream)
                    })
                {
                    self.selected = latest.id;
                }
            } else {
                self.hold_event = false;
                self.selected = self.rows.last().map_or(0, |e| e.id);
            }
        }
    }

    fn search(&mut self, ui: &mut Ui<'_>) {
        let (last, count, dropped) = self.log.stats();
        ui.text_input(&mut self.query)
            .small()
            .w_fill()
            .placeholder(tr("筛选域名、路径、方法、状态码"))
            .aria_label(tr("筛选抓包"));
        self.refresh(count, last);
        if !self.query.is_empty() && tool(ui, I::Close, tr("重置筛选")) {
            self.query.clear();
        }
        ui.text(format!("{}/{count}", self.rows.len()))
            .text_sm()
            .muted();
        if dropped > 0 {
            ui.text(translated!("淘汰 {dropped}", "Evicted {dropped}"))
                .text_sm()
                .muted();
        }
    }

    fn guide_page(&mut self, ui: &mut Ui<'_>) {
        let steps = match self.mode {
            1 => [
                translated!(
                    "填写测试服务来源，例如 https://api.example.org，仅保留协议、主机和端口。",
                    "Enter the test origin, such as https://api.example.org. Omit paths and queries."
                ),
                translated!(
                    "开始抓包，复制测试 API 地址，在本机客户端中替换原地址，保留接口路径。",
                    "Start capture. Use the copied base URL in your local client and keep the endpoint path."
                ),
                translated!(
                    "发送请求，在这里查看响应。结束后停止抓包，恢复客户端原地址。",
                    "Send a request and inspect the response here. Stop capture and restore the original URL."
                ),
            ],
            2 => [
                translated!(
                    "首次使用先导出浏览器扩展，在 Chrome 或 Edge 扩展页开启开发者模式，加载 WingApi-DevTools 文件夹。",
                    "Export the extension once. In Chrome or Edge, enable developer mode and load the unpacked WingApi-DevTools folder."
                ),
                translated!(
                    "填写网页实际调用的 API 来源并开始抓包。复制完整配对地址，包括 # 后面的内容。",
                    "Enter the API origin used by the page. Start capture and copy the entire pairing URL, including the fragment."
                ),
                translated!(
                    "打开目标页开发者工具，在 WingApi 面板粘贴地址并开始。刷新网页，结束后在两端停止。每次重启需重新配对。",
                    "Paste the URL in the WingApi panel of the page’s developer tools. Start and refresh. Stop on both sides and pair again next time."
                ),
            ],
            3 => [
                translated!(
                    "连接同一测试 Wi-Fi，填写服务来源和手机 IPv4。App 保留原 API 地址。",
                    "Join the same test Wi-Fi. Enter the test origin and phone’s IPv4 address. Keep the app’s original URL."
                ),
                translated!(
                    "开始抓包。在手机当前 Wi-Fi 的代理设置中选择手动，分别填入上方显示的服务器和端口。",
                    "Start capture. Set the phone’s Wi-Fi proxy to Manual and enter the server and port shown above."
                ),
                translated!(
                    "仅支持遵循代理的 App，其他服务会被拒绝。结束前先恢复手机代理。",
                    "Use an app that honors the system proxy. Only the selected origin and phone are allowed. Restore proxy settings before stopping."
                ),
            ],
            4 => [
                translated!(
                    "填写目标服务来源，例如 http://api.example.org。仅允许本机访问此服务。",
                    "Enter the test origin, such as http://api.example.org. Only local clients can access it."
                ),
                translated!(
                    "开始抓包，将显示的服务器和端口填入测试客户端的 HTTP 代理设置。保留原 API 地址。",
                    "Start capture and enter the server and port as your client’s HTTP proxy. Keep its original API URL."
                ),
                translated!(
                    "发送请求，输入 SSE 或 WS 筛选消息。完成后先恢复原代理，再停止抓包。",
                    "Send a request. Filter by SSE or WS. Restore the previous proxy before stopping."
                ),
            ],
            _ => [
                translated!(
                    "开始抓包后在 WingApi 发送 HTTP、GraphQL 或 SSE 请求，或新建 WebSocket 连接。",
                    "Start capture before sending HTTP, GraphQL or SSE requests or opening a WebSocket in WingApi."
                ),
                translated!(
                    "切换到接口标签发送请求。点「底部分屏」可边调试边看记录，关闭标签后仍会记录。",
                    "Send a request in an API tab. Use the bottom panel to watch traffic. Closing the capture tab keeps recording."
                ),
                translated!(
                    "从底栏「抓包中」回到这里，点击记录查看请求和响应。完成后点「停止抓包」。",
                    "Return via Capturing in the status bar. Select a row to inspect the request and response. Stop when done."
                ),
            ],
        };
        let t = ui.theme();
        let inset = ((ui.available_width() - 580.) / 2.).clamp(8., 240.);
        line(ui);
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().px(inset).py(28).gap(18).children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.icon(I::FileText).size(18).text_color(blue(t));
                    ui.heading(tr("抓包指南"));
                    ui.spacer();
                    if self.log.stats().1 > 0 {
                        if ui.button(tr("返回记录")).small().icon(I::ArrowLeft).clicked() { self.guide = false; }
                    } else if self.active() {
                        ui.text(tr("等待请求")).text_sm().muted();
                    }
                });
                for (i, text) in steps.iter().enumerate() {
                    ui.row().w_fill().gap(12).children(|ui| {
                        ui.column().w(23).h(23).rounded(7).bg(selected(t)).center().children(|ui| {
                            ui.text(i + 1).text_sm().font_semibold().text_color(blue(t));
                        });
                        ui.text(text).w_fill().line_height(23);
                    });
                }
                ui.column().w_fill().bg(t.muted).rounded(9).p(16).gap(9).children(|ui| {
                    ui.text(tr("筛选与对比")).font_semibold();
                    ui.text(translated!("按 POST /shelves 409 组合筛选，或输入 SSE、WS 查看消息。HTTP 记录可设为基准进行对比。", "Filter by POST /shelves 409, SSE or WS. Pin an HTTP request and select another to compare.")).w_fill().text_sm();
                    ui.text(translated!("可直接拖入 HAR。仅保留最近 1,000 条或约 16 MiB，导出前请检查敏感数据。", "Drop a HAR file here. Up to 1,000 records or about 16 MiB are retained. Review sensitive data before exporting.")).w_fill().text_sm().muted();
                });
            });
        });
    }

    fn render(&mut self, ui: &mut Ui<'_>, view: &mut CaptureView, manage: &mut bool) {
        self.controls(ui, view, manage);
        if self.guide || self.log.stats().1 == 0 {
            self.guide_page(ui);
            return;
        }
        ui.row()
            .w_fill()
            .gap(6)
            .h(32)
            .items_center()
            .children(|ui| {
                self.search(ui);
                if ui
                    .button(tr("转为集合"))
                    .small()
                    .disabled(self.rows.is_empty())
                    .clicked()
                {
                    let requests = self
                        .rows
                        .iter()
                        .filter(|r| !r.is_observation())
                        .cloned()
                        .collect::<Vec<_>>();
                    if requests.is_empty() {
                        self.message = tr("请选择 HTTP 请求，流消息和隧道仅供查看").into();
                    } else {
                        self.action = Some(Action::Batch(requests));
                    }
                }
                if ui
                    .button(tr("导出 HAR"))
                    .small()
                    .ghost()
                    .disabled(self.rows.is_empty() || self.saving.is_some())
                    .tooltip(tr("导出筛选结果，分享前请核对业务数据"))
                    .clicked()
                {
                    self.export = self.rows.clone();
                    ui.show_file_dialog(
                        "capture-export",
                        FileDialog::save_file()
                            .file_name("capture.har")
                            .filter("HAR", &["har"]),
                    );
                }
                if ui.button(tr("清空")).small().ghost().clicked() {
                    self.log.clear();
                    self.cache = Default::default();
                    self.query.clear();
                    self.filter.clear();
                    self.pinned = None;
                    self.rows.clear();
                    self.display = Default::default();
                    self.message.clear();
                    self.loading = None;
                }
            });
        line(ui);
        if self.rows.is_empty() {
            ui.column().fill().center().children(|ui| {
                ui.text(tr("没有匹配的记录")).muted();
            });
            return;
        }
        let width = ui.available_width();
        let t = ui.theme();
        if width >= 780. {
            ui.row().fill().gap(10).children(|ui| {
                ui.column().w(width * 0.46).h_fill().children(|ui| {
                    self.list(ui);
                });
                ui.column().w(1).h_fill().bg(t.border).children(|_| {});
                ui.column().fill().gap(7).children(|ui| self.detail(ui));
            });
        } else {
            let height = (ui.window_size().1 * 0.25).clamp(92., 222.);
            ui.column().w_fill().h(height).children(|ui| {
                self.list(ui);
            });
            line(ui);
            self.detail(ui);
        }
    }

    fn list(&mut self, ui: &mut Ui<'_>) -> bool {
        let t = ui.theme();
        let wide = ui.available_width() >= 610.;
        let mut clicked = false;
        ui.row()
            .h(28)
            .w_fill()
            .px(8)
            .gap(6)
            .items_center()
            .children(|ui| {
                if wide {
                    ui.text("#").text_sm().muted().w(42);
                }
                ui.text(tr("来源")).text_sm().muted().w(54);
                ui.text(tr("方法")).text_sm().muted().w(51);
                ui.text(tr("路径")).text_sm().muted().w_fill();
                ui.text(tr("状态")).text_sm().muted().w(39);
                ui.text(tr("耗时")).text_sm().muted().w(56);
            });
        ui.list(self.rows.len())
            .row_height(32)
            .fill()
            .show(|ui, i| {
                let e = &self.rows[self.rows.len() - 1 - i];
                let (_, r) = ui
                    .row()
                    .w_fill()
                    .h(32)
                    .px(8)
                    .gap(6)
                    .items_center()
                    .rounded(5)
                    .bg(if e.id == self.selected {
                        selected(t)
                    } else {
                        t.surface
                    })
                    .hover(|s| s.bg(t.muted))
                    .children_with_response(|ui| {
                        if wide {
                            ui.text(format!("#{}", e.id)).text_sm().muted().w(42);
                        }
                        ui.text(match e.source {
                            "Mobile" => tr("手机"),
                            "Browser" => tr("浏览器"),
                            "Live" => tr("本机"),
                            "Proxy" => tr("代理"),
                            other => other,
                        })
                        .w(54)
                        .text_sm()
                        .muted()
                        .truncate();
                        ui.text(match e.method.as_str() {
                            "WS-OUT" => "WS ↑",
                            "WS-IN" => "WS ↓",
                            method => method,
                        })
                        .mono()
                        .font_semibold()
                        .text_size(11)
                        .text_color(if e.is_observation() {
                            blue(t)
                        } else {
                            method_color(t, &e.method)
                        })
                        .w(51);
                        let target = e.target();
                        let path = target
                            .split_once("://")
                            .and_then(|(_, s)| s.find('/').map(|i| &s[i..]))
                            .unwrap_or(target);
                        let title;
                        let label = if let Some(info) = &e.event {
                            title = format!("#{}  {}  ·  {}", info.seq, info.name, path);
                            &title[..]
                        } else if e.method == "TLS" || wide {
                            target
                        } else {
                            path
                        };
                        ui.text(label)
                            .text_sm()
                            .w_fill()
                            .truncate()
                            .tooltip(e.target());
                        ui.text(e.status)
                            .mono()
                            .text_sm()
                            .w(39)
                            .text_color(match e.status {
                                200..=299 => method_color(t, "GET"),
                                0 | 400.. => t.danger,
                                _ => t.foreground,
                            });
                        ui.text(format!("{} ms", e.elapsed_ms))
                            .text_sm()
                            .muted()
                            .w(56);
                    });
                if r.clicked() {
                    self.hold_event = e.event.is_some();
                    self.selected = e.id;
                    clicked = true;
                }
            });
        clicked
    }
    fn detail(&mut self, ui: &mut Ui<'_>) {
        let Ok(index) = self.rows.binary_search_by_key(&self.selected, |e| e.id) else {
            return;
        };
        let e = &self.rows[index];
        if e.is_observation() {
            let active = self.active();
            let t = ui.theme();
            ui.row()
                .h(32)
                .w_fill()
                .gap(8)
                .items_center()
                .children(|ui| {
                    ui.text(match e.method.as_str() {
                        "WS-IN" => tr("WebSocket · 接收"),
                        "WS-OUT" => tr("WebSocket · 发送"),
                        "SSE" => tr("SSE · 事件"),
                        _ => tr("HTTPS · 加密隧道"),
                    })
                    .font_semibold()
                    .text_color(blue(t));
                    if let Some(ev) = &e.event {
                        ui.text(format!("#{}   {}", ev.seq, ev.name))
                            .truncate()
                            .w_fill()
                            .text_sm();
                        if active
                            && ui
                                .button(if self.hold_event {
                                    tr("跟随最新")
                                } else {
                                    tr("暂停跟随")
                                })
                                .ghost()
                                .small()
                                .clicked()
                        {
                            self.hold_event = !self.hold_event;
                            if !self.hold_event
                                && let Some(last) = self.rows.iter().rev().find(|r| {
                                    r.event
                                        .as_ref()
                                        .is_some_and(|other| other.stream == ev.stream)
                                })
                            {
                                self.selected = last.id;
                            }
                        }
                        let key = format!("@{}", ev.stream);
                        if self.query == key {
                            if ui.button(tr("全部连接")).small().clicked() {
                                self.query.clear();
                            }
                        } else if ui.button(tr("同一连接")).small().clicked() {
                            self.query = key;
                        }
                    }
                });
            let ws;
            let target = if e.method.starts_with("WS-") {
                ws = e.target().replacen("http", "ws", 1);
                &ws[..]
            } else {
                e.target()
            };
            ui.text(target)
                .mono()
                .text_sm()
                .muted()
                .w_fill()
                .truncate()
                .tooltip(target);
            if let Some(ev) = &e.event {
                ui.row()
                    .w_fill()
                    .gap(12)
                    .h(32)
                    .px(9)
                    .items_center()
                    .bg(t.muted)
                    .rounded(6)
                    .children(|ui| {
                        ui.text(translated!("首条 {} ms", "First {} ms", ev.first_ms))
                            .text_sm();
                        ui.text(translated!("间隔 {} ms", "Gap {} ms", ev.gap_ms))
                            .text_sm();
                        ui.text(format!("{} B", e.response.bytes)).text_sm().muted();
                    });
            }
            if self.display.0 != e.id {
                let text = if e.method == "TLS" {
                    tr("仅记录隧道连接状态和建连耗时，未读取加密内容。").into()
                } else if e.response.omitted {
                    tr("二进制、超限或无法按字段脱敏的消息仅记录元数据。").into()
                } else {
                    serde_json::from_str::<Value>(&e.response.body)
                        .map(|v| dialogs::pretty(&v))
                        .unwrap_or_else(|_| e.response.body.clone())
                };
                self.display = (e.id, 0, 0, text);
            }
            let width = ui.available_width();
            panels::code(ui, &self.display.3, width, false);
            return;
        }
        ui.row()
            .h(30)
            .w_fill()
            .gap(5)
            .items_center()
            .children(|ui| {
                editor::tabs(ui, &mut self.tab, &[tr("请求"), tr("响应"), tr("对比")], 3);
                ui.spacer();
                if let Some(before) = &self.pinned {
                    if ui
                        .button(translated!("取消基准 #{}", "Unpin #{}", before.id))
                        .ghost()
                        .small()
                        .clicked()
                    {
                        self.pinned = None;
                        self.tab = 0;
                    }
                } else if ui.button(tr("设为基准")).ghost().small().clicked() {
                    self.pinned = Some(e.clone());
                }
            });
        ui.row()
            .h(28)
            .w_fill()
            .gap(5)
            .items_center()
            .children(|ui| {
                ui.text(format!("#{}", e.id)).text_sm().muted();
                ui.text(e.target())
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate()
                    .tooltip(e.target());
                for (label, kind) in [
                    ("打开请求", "api"),
                    ("存为用例", "case"),
                    ("存为 Mock", "mock"),
                ] {
                    if ui
                        .button(tr(label))
                        .small()
                        .disabled(kind == "mock" && e.response.omitted)
                        .clicked()
                    {
                        match core::item(e, kind) {
                            Ok(d) => self.action = Some(Action::Draft(Box::new(d), kind == "case")),
                            Err(err) => self.message = err,
                        }
                    }
                }
            });
        let pin = self.pinned.as_ref().map_or(0, |e| e.id);
        if (e.id, pin, self.tab) != (self.display.0, self.display.1, self.display.2) {
            let text = if self.tab == 2 {
                self.pinned.as_ref().map_or_else(
                    || tr("请选择一条记录设为基准，再选择另一条记录。").into(),
                    |a| dialogs::pretty(&core::diff(a, e, true)),
                )
            } else {
                let (mut s, m) = if self.tab == 0 {
                    (format!("{} {}\n", e.method, e.url), &e.request)
                } else {
                    (
                        format!(
                            "HTTP {} · {} ms · {} B\n",
                            e.status, e.elapsed_ms, e.response.bytes
                        ),
                        &e.response,
                    )
                };
                for (k, v) in &m.headers {
                    s.push_str(&format!("{k}: {v}\n"));
                }
                s.push('\n');
                if m.omitted {
                    s.push_str(tr("正文缺失、超限或无法按字段脱敏，已省略。"));
                } else if let Ok(value) = serde_json::from_str::<Value>(&m.body) {
                    s.push_str(&dialogs::pretty(&value));
                } else {
                    s.push_str(&m.body);
                }
                s
            };
            self.display = (e.id, pin, self.tab, text);
        }
        let width = ui.available_width();
        panels::code(ui, &self.display.3, width, false);
    }
}

impl Extensions {
    pub(in crate::desk) fn recording(&self) -> Option<Log> {
        self.capture
            .as_ref()
            .filter(|p| p.recording)
            .map(|p| p.log.writer())
    }
    pub(in crate::desk) fn capturing(&self) -> bool {
        self.capture.as_deref().is_some_and(Panel::active)
    }
    pub(in crate::desk) fn show_capture(&mut self) {
        self.open = false;
        self.capture_view = CaptureView::Tab;
    }

    pub(in crate::desk) fn leave_capture(&mut self) {
        if self.capture_view == CaptureView::Tab {
            self.capture_view = CaptureView::Background;
        }
    }

    pub(in crate::desk) fn capture_status(&mut self, ui: &mut Ui<'_>) -> bool {
        if let Some(p) = self.capture.as_deref_mut() {
            if self.capture_view != CaptureView::Tab
                && (p.starting.is_some() || p.loading.is_some() || p.saving.is_some())
            {
                p.poll(ui, false);
            }
            if p.server.is_some() {
                ui.request_repaint_after(std::time::Duration::from_millis(200));
            }
            if p.active() {
                let (_, n, dropped) = p.log.stats();
                let label = format!("{} · {}", tr("抓包中"), n + dropped);
                return ui
                    .button(label)
                    .aria_label(tr("抓包中"))
                    .small()
                    .icon(I::Play)
                    .clicked();
            }
        }
        ui.button(tr("抓包"))
            .small()
            .ghost()
            .aria_label(tr("打开抓包"))
            .clicked()
    }

    pub(in crate::desk) fn capture_tab(&mut self, ui: &mut Ui<'_>, compact: bool) {
        let t = ui.theme();
        let active = self.capture_view == CaptureView::Tab;
        let (close, response) = ui
            .row()
            .w(if compact { 77. } else { 100. })
            .h(TAB)
            .px(6)
            .gap(5)
            .rounded(7)
            .items_center()
            .bg(if active { selected(t) } else { t.surface })
            .hover(|s| s.bg(if active { selected(t) } else { t.muted }))
            .children_with_response(|ui| {
                if !compact {
                    if self.capturing() {
                        ui.text("●").text_color(t.danger).text_sm();
                    } else {
                        ui.icon(I::Globe).size(13).text_color(dim(t));
                    }
                }
                ui.text(tr("抓包")).w_fill().truncate();
                tool(ui, I::Close, tr("关闭抓包标签"))
            });
        if close {
            self.capture_view = CaptureView::Closed;
        } else if response.clicked() {
            self.show_capture();
        }
    }

    pub(in crate::desk) fn capture_page(&mut self, ui: &mut Ui<'_>) {
        let p = self.capture.get_or_insert_default();
        p.poll(ui, true);
        ui.column().fill().p(12).gap(7).children(|ui| {
            p.render(ui, &mut self.capture_view, &mut self.managing);
        });
    }

    pub(in crate::desk) fn capture_split(&mut self, ui: &mut Ui<'_>) {
        let p = self.capture.get_or_insert_default();
        // 按完整行预留空间，避免最下方只露出半条记录。
        let lines = ((ui.window_size().1 * 0.29 - 72.) / 32.)
            .round()
            .clamp(2., 7.);
        let height = 72. + lines * 32.;
        ui.column()
            .w_fill()
            .h(height)
            .px(10)
            .py(5)
            .gap(2)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(30)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        if ui
                            .button(tr("抓包"))
                            .small()
                            .ghost()
                            .icon(I::PanelRight)
                            .aria_label(tr("展开抓包"))
                            .clicked()
                        {
                            self.capture_view = CaptureView::Tab;
                        }
                        p.search(ui);
                        if p.active() {
                            if ui.button(tr("停止抓包")).small().clicked() {
                                p.stop();
                            }
                        } else if ui.button(tr("开始抓包")).small().primary().clicked() {
                            if p.mode == 0 {
                                p.recording = true;
                            } else {
                                self.capture_view = CaptureView::Tab;
                            }
                        }
                        if tool(ui, I::ChevronDown, tr("收起分屏")) {
                            self.capture_view = CaptureView::Background;
                        }
                    });
                if p.rows.is_empty() {
                    ui.column().fill().center().children(|ui| {
                        ui.text(if p.log.stats().1 == 0 {
                            tr("等待请求")
                        } else {
                            tr("没有匹配的记录")
                        })
                        .muted();
                    });
                } else if p.list(ui) {
                    p.guide = false;
                    self.capture_view = CaptureView::Tab;
                }
            });
    }
}
impl Desk {
    pub(in crate::desk) fn capture_action(&mut self, ui: &mut Ui<'_>) {
        let Some(action) = self
            .extensions
            .capture
            .as_mut()
            .and_then(|p| p.action.take())
        else {
            return;
        };
        self.extensions.leave_capture();
        match action {
            Action::Draft(mut item, case) => {
                item.service = Self::temporary(&self.ws);
                let mock = !item.responses.is_empty();
                self.open(*item, true);
                self.page().schedule = Schedule::Manual;
                self.page().capture_draft = true;
                if case {
                    self.popup(ui, Popup::SaveCase);
                } else if mock {
                    self.popup(ui, Popup::Save);
                }
                self.message = tr("已打开抓包草稿，请核对并补全凭据后发送。").into();
            }
            Action::Batch(rows) => {
                self.popup(ui, Popup::Import);
                self.dialog.parse_background(
                    move || {
                        let b = core::batch(&rows, "Capture", "api")?;
                        let (summary, b) = imports::report(b);
                        Ok(Preview::Report(summary, Box::new(b)))
                    },
                    ui.waker(),
                );
            }
        }
    }
}
