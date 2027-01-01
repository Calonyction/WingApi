//! 本机预览和静态导出共用已保存接口的增量快照。
mod editor;
pub(super) use editor::studio::Library;
use wingapi_app::docs::book::Outline;
mod site;
use super::*;
pub(super) use editor::{Editor, TAB};
use site::Site;
use std::collections::BTreeMap;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{Arc, RwLock},
    time::Duration,
};

struct Server {
    addr: SocketAddr,
    url: String,
    current: Arc<RwLock<Arc<Site>>>,
    stop: mpsc::Sender<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        // 唤醒阻塞的 accept，空闲时无需轮询。
        let addr = self.addr;
        std::thread::spawn(move || {
            let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(200));
        });
    }
}

impl Server {
    fn start(site: Arc<Site>) -> Result<Self> {
        let socket = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let addr = socket.local_addr().map_err(|e| e.to_string())?;
        let route = format!("/{}/", id("docs"));
        let url = format!("http://{addr}{route}");
        let (stop, rx) = mpsc::channel();
        let current = Arc::new(RwLock::new(site));
        let shared = current.clone();
        std::thread::spawn(move || {
            for incoming in socket.incoming() {
                let Ok(client) = incoming else { break };
                if !matches!(rx.try_recv(), Err(TryRecvError::Empty)) {
                    break;
                }
                let Ok(snapshot) = shared.read().map(|s| s.clone()) else {
                    break;
                };
                let _ = serve(client, addr, &route, &snapshot);
            }
        });
        Ok(Self {
            addr,
            url,
            stop,
            current,
        })
    }
}

fn accepts_gzip(header: &str) -> bool {
    header.split(',').any(|coding| {
        let mut parts = coding.trim().split(';');
        parts
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("gzip"))
            && parts.all(|p| {
                p.trim()
                    .strip_prefix("q=")
                    .is_none_or(|v| v.parse::<f32>().is_ok_and(|q| q > 0.))
            })
    })
}

fn serve(mut client: TcpStream, addr: SocketAddr, route: &str, site: &Site) -> std::io::Result<()> {
    let limit = Some(Duration::from_secs(2));
    client.set_read_timeout(limit)?;
    client.set_write_timeout(limit)?;
    let mut buf = [0; 8192];
    let mut n = 0;
    while n < buf.len() && !buf[..n].windows(4).any(|s| s == b"\r\n\r\n") {
        let k = client.read(&mut buf[n..])?;
        if k == 0 {
            return Ok(());
        }
        n += k;
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.lines();
    let path = lines
        .next()
        .and_then(|s| s.strip_prefix("GET "))
        .and_then(|s| s.split_once(" HTTP/1."))
        .and_then(|(url, _)| url.strip_prefix(route));
    let mut host = false;
    let mut gzip = false;
    let mut previous = "";
    for line in lines.take_while(|l| !l.is_empty()) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("Host") {
                host = v.trim() == addr.to_string()
            }
            if k.eq_ignore_ascii_case("Accept-Encoding") {
                gzip = accepts_gzip(v)
            }
            if k.eq_ignore_ascii_case("If-None-Match") {
                previous = v.trim()
            }
        }
    }
    let Some((key, offset, len, zipped)) = path.filter(|_| host).and_then(|p| site.lookup(p, gzip))
    else {
        return client.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
    };
    let (mime, cache) = if matches!(path, Some("" | "index.html")) {
        ("text/html", "private, no-cache")
    } else {
        ("application/json", "private, max-age=3600, immutable")
    };
    let etag = format!("W/\"{key}\"");
    let common = format!(
        "Cache-Control: {cache}\r\nETag: {etag}\r\nVary: Accept-Encoding\r\nConnection: close\r\n"
    );
    if previous == etag {
        return write!(client, "HTTP/1.1 304 Not Modified\r\n{common}\r\n");
    }
    let encoding = if zipped {
        "Content-Encoding: gzip\r\n"
    } else {
        ""
    };
    write!(
        client,
        "HTTP/1.1 200 OK\r\n{common}{encoding}Content-Type: {mime}; charset=utf-8\r\nX-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {len}\r\n\r\n"
    )?;
    for i in (0..len).step_by(65536) {
        client.write_all(&site.read(offset + i as u64, (len - i).min(65536))?)?;
    }
    Ok(())
}

enum Target {
    Preview,
    Html(PathBuf),
    Directory(PathBuf),
}
struct Generated {
    site: Arc<Site>,
    parsed: usize,
    target: Target,
}

#[derive(Default)]
pub(super) struct Docs {
    outline: Option<Arc<Outline>>,
    server: Option<Server>,
    cache: Option<Arc<Site>>,
    task: Option<Receiver<Result<Generated>>>,
    result: Option<Result<(usize, Target)>>,
}
impl Docs {
    pub fn active(&self) -> bool {
        self.server.is_some() || self.task.is_some()
    }
    fn start(&mut self, ws: &Workspace, scope: Option<&str>, target: Target, wake: Waker) {
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        let previous = self.cache.clone();
        let root = ws.root.clone();
        let book = self.outline.clone().map(|tree| (tree, ws.clone()));
        let scope = scope.map(str::to_owned);
        let language = crate::language::Language::current();
        std::thread::spawn(move || {
            language.activate();
            let result = (|| {
                let (site, parsed) = if let Some((tree, ws)) = book {
                    Site::build_book(&ws, &tree, previous.as_ref())?
                } else {
                    Site::build(&root, scope.as_deref(), previous.as_ref())?
                };
                let target = match target {
                    Target::Directory(parent) => Target::Directory(site.export_site(&parent)?),
                    Target::Html(ref path) => {
                        site.export_html(path)?;
                        target
                    }
                    Target::Preview => target,
                };
                Ok(Generated {
                    site,
                    parsed,
                    target,
                })
            })();
            let _ = tx.send(result);
            wake.wake();
        });
    }
    fn accept(&mut self, generated: Generated) -> Result<(usize, Target)> {
        if matches!(generated.target, Target::Preview) {
            if let Some(server) = &self.server {
                *server.current.write().map_err(|_| "文档预览已停止")? = generated.site.clone();
            } else {
                self.server = Some(Server::start(generated.site.clone())?);
            }
            #[cfg(not(test))]
            if self.outline.is_some()
                && let Some(server) = &self.server
            {
                let url = server.url.clone();
                std::thread::spawn(move || {
                    #[cfg(target_os = "macos")]
                    let mut cmd = std::process::Command::new("/usr/bin/open");
                    #[cfg(windows)]
                    let mut cmd = std::process::Command::new("explorer.exe");
                    #[cfg(not(any(target_os = "macos", windows)))]
                    let mut cmd = std::process::Command::new("xdg-open");
                    let _ = cmd.arg(url).status();
                });
            }
        }
        self.cache = Some(generated.site);
        Ok((generated.parsed, generated.target))
    }
    pub fn render(&mut self, ui: &mut Ui<'_>, ws: &Workspace, scope: Option<&str>) {
        if let Some(rx) = &self.task {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                value => {
                    self.task = None;
                    self.result = Some(
                        value
                            .unwrap_or_else(|_| Err("文档生成中断".into()))
                            .and_then(|g| self.accept(g)),
                    );
                }
            }
        }
        ui.scroll().fill().children(|ui| {
            let compact = ui.window_size().1 < 640.;
            ui.column()
                .w_fill()
                .max_w(828)
                .self_center()
                .px(24)
                .py(if compact { 16 } else { 36 })
                .gap(if compact { 14 } else { 24 })
                .children(|ui| self.content(ui, ws, scope));
        });
    }

    fn content(&mut self, ui: &mut Ui<'_>, ws: &Workspace, scope: Option<&str>) {
        let t = ui.theme();
        let busy = self.task.is_some();
        let compact = ui.window_size().1 < 640.;
        let name = match scope {
            None if self.outline.is_some() => {
                let tree = self.outline.as_ref().unwrap();
                if english() && !tree.en.is_empty() {
                    &tree.en
                } else if tree.title == "本地工作区" {
                    tr("本地工作区")
                } else {
                    &tree.title
                }
            }
            Some(id) => ws
                .manifest
                .services
                .iter()
                .find(|c| c.id == id)
                .map(|c| match c.name.as_str() {
                    "" => id,
                    "我的接口" => tr("我的接口"),
                    name => name,
                })
                .unwrap_or(id),
            None => tr("全部集合"),
        };
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.heading(if self.outline.is_some() {
                tr("接口文档")
            } else {
                tr("在线接口文档")
            })
            .text_size(22);
            ui.icon(I::Layers).size(15).text_color(t.muted_foreground);
            ui.text(name).w_fill().truncate().muted().tooltip(name);
        });
        ui.row()
            .w_fill()
            .rounded(14)
            .bg(t
                .surface
                .mix(blue(t), if t.is_dark() { 0.12 } else { 0.075 }))
            .border(1, t.surface.mix(blue(t), 0.20))
            .p(if compact { 16 } else { 22 })
            .items_center()
            .gap(12)
            .children(|ui| {
                let running = self.server.is_some();
                ui.column().w_fill().gap(10).children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.heading(tr("本机预览"));
                        if running {
                            ui.text(tr("运行中")).text_sm().text_color(t.success);
                            ui.spacer();
                            self.clear_button(ui);
                        }
                    });
                    if let Some(server) = &self.server {
                        ui.text(&server.url).mono().w_fill().selectable();
                    } else {
                        ui.text(tr(
                            "在本机浏览器中查看文档，按需加载接口详情，适合大型项目。",
                        ))
                        .w_fill()
                        .muted();
                    }
                    ui.row().w_fill().pt(6).gap(8).children(|ui| {
                        let (label, icon) = if self.server.is_some() {
                            ("更新本机预览", I::Refresh)
                        } else {
                            ("生成本机预览", I::Play)
                        };
                        if ui
                            .button(tr(label))
                            .icon(icon)
                            .primary()
                            .disabled(busy)
                            .clicked()
                        {
                            self.start(ws, scope, Target::Preview, ui.waker())
                        }
                        if let Some(server) = &self.server
                            && ui
                                .button(tr("复制预览地址"))
                                .icon(I::Copy)
                                .outline()
                                .clicked()
                        {
                            ui.copy_text(&server.url)
                        }
                    });
                });
                if !running && ui.window_size().0 >= 900. {
                    preview_art(ui);
                }
            });
        ui.column().w_fill().gap(12).children(|ui| {
            ui.heading(tr("导出文档")).text_size(16);
            ui.column()
                .w_fill()
                .rounded(12)
                .border(1, t.border)
                .px(18)
                .children(|ui| {
                    if export_row(
                        ui,
                        I::Globe,
                        t.success,
                        "静态站点",
                        "导出网页和详情文件，部署到静态服务器后按需加载。",
                        "导出站点",
                        busy,
                    ) {
                        ui.show_file_dialog("site-dir", FileDialog::open_folder())
                    }
                    line(ui);
                    if export_row(
                        ui,
                        I::FileCode,
                        blue(t),
                        "单文件 HTML",
                        "所有详情打包为一个文件，双击即可离线浏览。",
                        "导出 HTML",
                        busy,
                    ) {
                        ui.show_file_dialog(
                            "site",
                            FileDialog::save_file()
                                .file_name("index.html")
                                .filter("HTML", &["html"]),
                        )
                    }
                });
        });
        if let Some([path]) = ui.file_dialog_result("site") {
            self.start(ws, scope, Target::Html(path.clone()), ui.waker())
        }
        if let Some([path]) = ui.file_dialog_result("site-dir") {
            self.start(ws, scope, Target::Directory(path.clone()), ui.waker())
        }
        if busy || self.result.is_some() || self.cache.is_some() {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                if busy {
                    ui.spinner().size(16);
                }
                self.status(ui, busy);
                if self.cache.is_some() && self.server.is_none() {
                    self.clear_button(ui);
                }
            });
        }
        ui.row().w_fill().gap(8).children(|ui| {
            ui.icon(I::ShieldCheck)
                .size(16)
                .text_color(t.muted_foreground);
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(tr("仅包含已保存的接口，不含参数值、脚本和请求正文。"))
                    .text_sm()
                    .muted()
                    .w_fill();
                ui.text(translated!("手写文档和示例将公开展示，发布前请检查敏感信息。","Authored docs and examples are included. Review sensitive information before publishing."))
                    .text_sm()
                    .muted()
                    .w_fill();
            });
        });
    }

    fn clear_button(&mut self, ui: &mut Ui<'_>) {
        let (label, icon) = if self.server.is_some() {
            ("停止服务并释放缓存", I::Stop)
        } else {
            ("释放缓存", I::Trash)
        };
        if ui
            .button(tr(label))
            .icon(icon)
            .ghost()
            .small()
            .disabled(self.task.is_some())
            .clicked()
        {
            self.server = None;
            self.cache = None;
            self.result = None;
        }
    }

    fn status(&self, ui: &mut Ui<'_>, busy: bool) {
        let t = ui.theme();
        let message = match &self.result {
            _ if busy => ui.text(tr("正在检查已保存接口的变更…")).muted(),
            Some(Err(e)) => ui.text(notice(e)).text_color(t.danger),
            Some(Ok((parsed, target))) => {
                let count = self.cache.as_ref().map_or(0, |s| s.count);
                let directory;
                let action = match target {
                    Target::Preview => tr("本机预览已更新"),
                    Target::Html(_) => tr("已导出单文件"),
                    Target::Directory(dir) => {
                        directory =
                            translated!("已生成站点 {}", "Site exported to {}", dir.display());
                        &directory
                    }
                };
                if self.outline.is_some() {
                    ui.text(translated!(
                        "{count} 个页面 · 更新 {parsed} 个页面 · {action}",
                        "{count} pages · {parsed} rebuilt · {action}"
                    ))
                } else if english() {
                    ui.text(format_args!(
                        "Requests: {count} · Files reparsed: {parsed} · {action}"
                    ))
                } else {
                    ui.text(format_args!(
                        "{count} 个接口 · 重新解析 {parsed} 个文件 · {action}"
                    ))
                }
                .muted()
            }
            None => return,
        };
        message.w_fill().text_sm().selectable();
    }
}

fn export_row(
    ui: &mut Ui<'_>,
    icon: I,
    color: cpui::Color,
    title: &str,
    detail: &str,
    action: &str,
    busy: bool,
) -> bool {
    let bg = ui.theme().surface.mix(color, 0.11);
    let pad = if ui.window_size().1 < 640. { 13 } else { 18 };
    ui.row()
        .w_fill()
        .py(pad)
        .gap(14)
        .items_center()
        .children(|ui| {
            ui.column()
                .w(38)
                .h(38)
                .rounded(10)
                .bg(bg)
                .center()
                .children(|ui| {
                    ui.icon(icon).size(21).text_color(color);
                });
            ui.column().w_fill().gap(5).children(|ui| {
                ui.text(tr(title)).font_semibold().text_size(14);
                ui.text(tr(detail)).text_sm().w_fill().muted();
            });
            ui.button(tr(action))
                .icon(I::Download)
                .w(126)
                .outline()
                .disabled(busy)
                .clicked()
        })
}

fn preview_art(ui: &mut Ui<'_>) {
    use cpui::Rect;
    let t = ui.theme();
    let accent = blue(t);
    let soft = t.surface.mix(accent, 0.26);
    ui.canvas(178, 106).pointer_events_none().paint(|p| {
        p.rounded(Rect::new(36., 17., 124., 82.), 9., soft);
        p.rounded(
            Rect::new(23., 7., 124., 82.),
            9.,
            t.surface.mix(accent, 0.45),
        );
        p.rounded(Rect::new(24., 8., 122., 80.), 8., t.surface);
        for x in [34., 41., 48.] {
            p.rounded(Rect::new(x, 15., 4., 4.), 2., soft);
        }
        p.rect(Rect::new(24., 25., 122., 1.), soft);
        p.rounded(Rect::new(34., 36., 24., 42.), 4., selected(t));
        p.rounded(Rect::new(67., 37., 38., 4.), 2., accent);
        for (y, w) in [(49., 62.), (59., 44.), (69., 55.)] {
            p.rounded(Rect::new(67., y, w, 4.), 2., soft);
        }
        p.rounded(Rect::new(120., 56., 44., 42.), 10., t.accent);
        p.icon(I::Code, Rect::new(128., 63., 28., 28.), t.accent_foreground);
        p.icon(I::Sparkle, Rect::new(2., 55., 15., 15.), accent);
        p.icon(I::Sparkle, Rect::new(154., 1., 12., 12.), accent);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(server: &Server, path: &str, headers: &str) -> (String, Vec<u8>) {
        let mut client = TcpStream::connect(server.addr).unwrap();
        write!(
            client,
            "GET /{}{path} HTTP/1.1\r\nHost: {}\r\n{headers}\r\n",
            server.url.splitn(4, '/').nth(3).unwrap(),
            server.addr
        )
        .unwrap();
        let mut res = Vec::new();
        client.read_to_end(&mut res).unwrap();
        let pos = res.windows(4).position(|s| s == b"\r\n\r\n").unwrap();
        let body = res.split_off(pos + 4);
        (String::from_utf8(res).unwrap(), body)
    }

    #[test]
    fn local_site() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/v1");
        let (site, _) = Site::build(&root, None, None).unwrap();
        let server = Server::start(site).unwrap();
        let (head, body) = get(&server, "", "Accept-Encoding: gzip;q=0\r\n");
        assert!(head.starts_with("HTTP/1.1 200") && !head.contains("Content-Encoding"));
        let page = String::from_utf8(body).unwrap();
        assert!(page.contains("版本列表") && !page.contains("editionCount"));
        let etag = head.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap();
        let (header, data) = get(&server, "", &format!("If-None-Match: {etag}\r\n"));
        assert!(header.contains("304") && data.is_empty());
        let (header, data) = get(&server, "", "Accept-Encoding: br, gzip\r\n");
        assert!(header.contains("Content-Encoding: gzip"));
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(&data[..])
            .read_to_string(&mut decoded)
            .unwrap();
        assert_eq!(decoded, page);
        let data: Value = serde_json::from_str(
            page.split_once("id=\"catalog\" type=\"application/json\">")
                .unwrap()
                .1
                .split_once("</script>")
                .unwrap()
                .0,
        )
        .unwrap();
        let row = data[1]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[1] == "版本列表")
            .unwrap();
        let key = data[2][row[6].as_u64().unwrap() as usize].as_str().unwrap();
        let (header, detail) = get(&server, &format!("details/{key}.json"), "");
        assert!(header.contains("immutable"));
        assert!(String::from_utf8(detail).unwrap().contains("editionCount"));
        assert!(
            get(&server, "../wingapi.yaml", "")
                .0
                .starts_with("HTTP/1.1 404")
        );
    }

    #[test]
    #[ignore = "使用一万份临时接口测量生成、增量更新和本机传输"]
    fn document_performance() {
        use std::{fs, time::Instant};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/v1");
        let docs = root.join("services/library");
        fs::create_dir_all(&docs).unwrap();
        fs::create_dir(root.join("models")).unwrap();
        fs::copy(src.join("wingapi.yaml"), root.join("wingapi.yaml")).unwrap();
        for file in fs::read_dir(src.join("models")).unwrap().flatten() {
            fs::copy(file.path(), root.join("models").join(file.file_name())).unwrap();
        }
        let template = fs::read_to_string(src.join("services/library/editions.yaml")).unwrap();
        let unique = std::env::var_os("WINGAPI_DOCS_UNIQUE").is_some();
        let save = |i: usize, v: usize| {
            let t = template
                .replace("op_library_editions", &format!("op_{i}"))
                .replace("版本列表", &format!("版本列表 {i}"))
                .replace("editions", &format!("editions/{i}"));
            fs::write(
                docs.join(format!("op_{i}.yaml")),
                if unique {
                    format!(
                        "{t}\ndescription: 接口 {i} 版本{v} {}\n",
                        "文档说明".repeat(100)
                    )
                } else if v == 0 {
                    t
                } else {
                    format!("{t}\ndescription: 版本{v}\n")
                },
            )
            .unwrap();
        };
        fn bench<T>(n: usize, mut f: impl FnMut(usize) -> T) -> (f64, T) {
            let mut times = Vec::new();
            let mut last = None;
            for i in 0..=n {
                drop(last.take());
                let now = Instant::now();
                last = Some(f(i));
                if i != 0 {
                    times.push(now.elapsed().as_secs_f64() * 1000.)
                }
            }
            times.sort_by(f64::total_cmp);
            (times[n / 2], last.unwrap())
        }
        let mut prev = 0;
        for n in [100, 1000, 10000] {
            for i in prev..n {
                save(i, 0)
            }
            prev = n;
            let (full, (site, parsed)) = bench(5, |_| Site::build(root, None, None).unwrap());
            assert_eq!(parsed, n);
            let (cached, _) = bench(5, |_| Site::build(root, None, Some(&site)).unwrap());
            let (single, (_, parsed)) = bench(5, |i| {
                save(0, i + 1);
                Site::build(root, None, Some(&site)).unwrap()
            });
            assert_eq!(parsed, 1);
            save(0, 0);
            let plain = site.lookup("", false).unwrap().2;
            let gzip = site.lookup("", true).unwrap().2;
            let detail = site
                .lookup(&format!("details/{}.json", site.keys[0]), true)
                .unwrap()
                .2;
            let server = Server::start(site).unwrap();
            let (transfer, _) = bench(21, |_| get(&server, "", "Accept-Encoding: gzip\r\n"));
            println!(
                "n={n} full_ms={full:.2} cached_ms={cached:.2} edit_ms={single:.2} html_bytes={plain} gzip_bytes={gzip} detail_bytes={detail} get_ms={transfer:.3}"
            );
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    project: Docs,
    book: Docs,
    from_editor: bool,
    use_book: bool,
    collection: Option<(String, Docs)>,
    scoped: bool,
}

impl Panel {
    pub fn active(&self) -> bool {
        self.project.active()
            || self.book.active()
            || self
                .collection
                .as_ref()
                .is_some_and(|(_, doc)| doc.active())
    }
    fn show_book(&mut self, tree: &Outline) {
        if self
            .book
            .outline
            .as_ref()
            .is_none_or(|old| old.id != tree.id)
        {
            self.book = Docs::default();
        }
        self.book.outline = Some(Arc::new(tree.clone()));
        self.from_editor = true;
        self.use_book = true;
        self.scoped = false;
        self.open = true;
    }
    pub fn show(&mut self, id: Option<&str>) {
        self.from_editor = false;
        self.use_book = false;
        if let Some(key) = id
            && self.collection.as_ref().is_none_or(|(id, _)| id != key)
        {
            self.collection = Some((key.to_owned(), Docs::default()));
        }
        self.scoped = id.is_some();
        self.open = true;
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, ws: &Workspace) {
        let t = ui.theme();
        let inset = ui.title_bar_insets();
        ui.column().fill().bg(t.surface).children(|ui| {
            ui.row()
                .w_fill()
                .h(52)
                .pl(inset.left + 18.)
                .pr(inset.right + 18.)
                .drag_window()
                .gap(9)
                .items_center()
                .children(|ui| {
                    if self.from_editor {
                        if ui
                            .button(translated!("返回文档", "Back to docs"))
                            .icon(I::ArrowLeft)
                            .small()
                            .ghost()
                            .clicked()
                            || ui.key_pressed(Key::Escape)
                        {
                            self.open = false;
                        }
                        ui.spacer();
                        let mut index = usize::from(!self.use_book);
                        crate::desk::editor::tabs(
                            ui,
                            &mut index,
                            &[
                                if english() {
                                    "Current site"
                                } else {
                                    "当前站点"
                                },
                                tr("全部集合"),
                            ],
                            2,
                        );
                        self.use_book = index == 0;
                        return;
                    }
                    ui.icon(I::FileText).size(17).text_color(blue(t));
                    ui.heading(tr("接口文档"));
                    let name = &ws.manifest.name;
                    ui.text(if name == "本地工作区" {
                        tr("本地工作区")
                    } else {
                        name
                    })
                    .w_fill()
                    .truncate()
                    .muted();
                    if ui
                        .button(tr("返回工作区"))
                        .icon(I::ArrowLeft)
                        .ghost()
                        .clicked()
                        || ui.key_pressed(Key::Escape)
                    {
                        self.open = false;
                    }
                });
            line(ui);
            if self.use_book {
                ui.key("book-export", |ui| self.book.render(ui, ws, None));
            } else if self.scoped
                && let Some((id, docs)) = &mut self.collection
            {
                docs.render(ui, ws, Some(id));
            } else {
                self.project.render(ui, ws, None);
            }
        });
    }
}
