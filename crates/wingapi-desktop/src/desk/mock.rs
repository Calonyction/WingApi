//! 项目服务按需启动，接口编辑器只维护响应。发送始终使用原有 HTTP 流程。
use super::*;
use cpui::Color;
use std::collections::BTreeMap;
use wingapi_app::mock::{self, Route, Router, Server};

pub(super) const TAB: usize = 12;

struct Rule {
    route: mock::EncodedRoute,
    search: String,
}

struct Index {
    ws: Workspace,
    rules: BTreeMap<String, Arc<Rule>>,
    positions: Vec<usize>,
}

// 只在目录变更后检查文件版本。未修改的接口复用已有规则，普通请求不读取响应文件。
fn collect(ws: Workspace, previous: Option<Arc<Index>>) -> Result<(Index, Router)> {
    let mut rules = BTreeMap::new();
    let mut positions = Vec::new();
    let mut table = Router::default();
    for (i, item) in ws.items.iter().enumerate().filter(|(_, it)| !it.deleted) {
        let linked = item.kind == "Case" && !item.snapshot;
        let rule = if let Some(old) = &previous
            && ws.version_matches(&old.ws, &item.id)
            && (!linked || ws.version_matches(&old.ws, &item.operation_ref))
        {
            let Some(rule) = old.rules.get(&item.id) else {
                continue;
            };
            rule.clone()
        } else {
            let doc = ws.read_item_at(i)?;
            if !doc.responses.iter().any(|r| r["mock"] == true) {
                continue;
            }
            let resolved;
            let source = if linked {
                resolved = ws.resolve(&doc)?;
                &resolved
            } else {
                &doc
            };
            let Some(route) = Route::saved(source)? else {
                continue;
            };
            let search = format!(
                "{} {} {} {} {}",
                route.method, route.path, item.name, item.service, item.folder
            )
            .to_lowercase();
            Arc::new(Rule {
                route: route.encode()?,
                search,
            })
        };
        rule.route.add(&mut table).map_err(|e| {
            format!(
                "{} · {} {} · {}",
                item.name,
                rule.route.method,
                rule.route.path,
                tr(&e)
            )
        })?;
        positions.push(i);
        rules.insert(item.id.clone(), rule);
    }
    Ok((
        Index {
            ws,
            rules,
            positions,
        },
        table,
    ))
}

#[derive(Default)]
pub(super) struct Panel {
    server: Option<Server>,
    url: String,
    port: String,
    index: Option<Arc<Index>>,
    table: Option<Router>,
    loading: Option<Receiver<Result<(Index, Router)>>>,
    version: Option<u64>,
    query: String,
    rows: Vec<usize>,
    error: String,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Panel {
    #[cfg(test)]
    pub(super) fn route_count(&self) -> usize {
        self.index.as_ref().map_or(0, |i| i.rules.len())
    }

    pub(super) fn active(&self) -> bool {
        self.server.is_some()
    }
    pub(super) fn url(&self) -> Option<&str> {
        self.server.as_ref().map(|_| self.url.as_str())
    }

    fn filter(&mut self) {
        self.rows.clear();
        let Some(index) = &self.index else { return };
        let q = self.query.trim().to_lowercase();
        self.rows.extend(
            index.positions.iter().copied().filter(|&i| {
                q.is_empty() || index.rules[&index.ws.items[i].id].search.contains(&q)
            }),
        );
    }

    fn refresh(&mut self, ws: &Workspace, ui: &mut Ui<'_>) -> Result<()> {
        if let Some(rx) = &self.loading {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return Ok(()),
                Err(_) => Err(tr("加载 Mock 失败").into()),
            };
            self.loading = None;
            if self.version == Some(ws.catalog_version()) {
                let (index, table) = result?;
                if index.rules.is_empty() {
                    self.stop();
                }
                if let Some(server) = &self.server {
                    server.replace(table)?;
                } else {
                    self.table = Some(table);
                }
                self.index = Some(Arc::new(index));
                self.filter();
            }
        }
        if self.version == Some(ws.catalog_version()) {
            return Ok(());
        }
        self.version = Some(ws.catalog_version());
        if self.active() {
            self.error.clear();
        }
        self.table = None;
        let (tx, rx) = mpsc::channel();
        let wake = ui.waker();
        let source = ws.clone();
        let previous = self.index.clone();
        std::thread::Builder::new()
            .name("wingapi-mock".into())
            .spawn(move || {
                if tx.send(collect(source, previous)).is_ok() {
                    wake.wake();
                }
            })
            .map_err(|e| e.to_string())?;
        self.loading = Some(rx);
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        let port = match self.port.trim() {
            "" => 0,
            s => s.parse().map_err(|_| tr("端口需为 0–65535"))?,
        };
        let table = self.table.take().ok_or(tr("请先配置 Mock 响应"))?;
        self.version = None;
        let server = mock::start(table, port)?;
        self.url = server.url();
        self.port = self.url.rsplit_once(':').unwrap().1.into();
        self.version = self.index.as_ref().map(|i| i.ws.catalog_version());
        self.server = Some(server);
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop();
            self.version = None;
        }
    }

    fn render(&mut self, ui: &mut Ui<'_>) -> Option<String> {
        let mut open = None;
        let t = ui.theme();
        let height = (ui.window_size().1 - 260.).clamp(96., 352.);
        ui.column().w_fill().gap(12).children(|ui| {
            ui.row()
                .w_fill()
                .h(26)
                .gap(9)
                .items_center()
                .children(|ui| {
                    ui.icon(I::Server).size(18).text_color(blue(t));
                    ui.heading(tr("项目 Mock"));
                    if self.active() {
                        ui.badge(tr("运行中")).success();
                    } else {
                        ui.text(tr("未启动")).muted().text_sm();
                    }
                    ui.spacer();
                    if tool(ui, I::Close, tr("关闭")) {
                        ui.close_dialog("mock");
                    }
                });
            ui.row()
                .w_fill()
                .h(44)
                .px(10)
                .gap(8)
                .rounded(7)
                .bg(t.muted)
                .items_center()
                .children(|ui| {
                    if self.active() {
                        ui.text(&self.url).mono().text_color(t.success);
                        if tool(ui, I::Copy, tr("复制地址")) {
                            ui.copy_text(&self.url);
                        }
                        ui.spacer();
                        if ui.button(tr("停止")).icon(I::Stop).danger().clicked() {
                            self.stop();
                            ui.request_repaint();
                        }
                    } else {
                        ui.text("http://127.0.0.1:").mono();
                        ui.text_input(&mut self.port)
                            .w(88)
                            .placeholder(tr("自动"))
                            .aria_label(tr("Mock 端口"))
                            .tooltip(tr("仅监听 127.0.0.1，端口填 0 自动分配。"));
                        ui.spacer();
                        if ui
                            .button(tr("启动 Mock"))
                            .icon(I::Play)
                            .primary()
                            .disabled(
                                self.table.is_none()
                                    || self.index.as_ref().is_none_or(|i| i.rules.is_empty()),
                            )
                            .clicked()
                        {
                            if let Err(e) = self.start() {
                                self.error = e;
                            } else {
                                self.error.clear();
                            }
                            ui.request_repaint();
                        }
                    }
                });
            if !self.error.is_empty() {
                ui.text(notice(&self.error))
                    .text_color(t.danger)
                    .text_sm()
                    .w_fill()
                    .truncate()
                    .tooltip(&self.error);
            }
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                if ui
                    .text_input(&mut self.query)
                    .w_fill()
                    .placeholder(tr("搜索接口、路径或方法"))
                    .aria_label(tr("搜索 Mock"))
                    .changed()
                {
                    self.filter();
                }
                let n = self.rows.len();
                ui.text(if n == 1 {
                    translated!("1 个接口", "1 endpoint")
                } else {
                    translated!("{n} 个接口", "{n} endpoints")
                })
                .muted()
                .text_sm();
                if let Some(server) = &self.server {
                    let (_, hits, misses) = server.counts();
                    ui.text(translated!(
                        "命中 {hits} · 未匹配 {misses}",
                        "Hits {hits} · Misses {misses}"
                    ))
                    .muted()
                    .text_sm();
                    ui.request_repaint_after(std::time::Duration::from_secs(1));
                }
            });
            line(ui);
            if self.loading.is_some() {
                ui.text(tr("正在加载…")).muted();
            } else if self.rows.is_empty() {
                ui.text(if self.query.is_empty() {
                    tr("打开接口的 Mock 标签，保存第一个响应。")
                } else {
                    tr("没有匹配的接口")
                })
                .muted();
            } else if let Some(index) = &self.index {
                ui.list(self.rows.len())
                    .row_height(42)
                    .h(height.min(42. * self.rows.len() as f32))
                    .show(|ui, i| {
                        let it = &index.ws.items[self.rows[i]];
                        let route = &index.rules[&it.id].route;
                        let (go, r) = ui
                            .row()
                            .h(42)
                            .w_fill()
                            .items_center()
                            .gap(10)
                            .px(8)
                            .rounded(6)
                            .hover(|s| s.bg(t.muted))
                            .children_with_response(|ui| {
                                ui.text(&route.method)
                                    .font_semibold()
                                    .text_sm()
                                    .w(58)
                                    .text_color(method_color(t, &route.method));
                                ui.text(&it.name).w_fill().truncate().tooltip(&it.name);
                                ui.text(&route.path)
                                    .w_fill()
                                    .mono()
                                    .muted()
                                    .text_sm()
                                    .truncate_middle()
                                    .tooltip(&route.path);
                                ui.text(route.status)
                                    .w(33)
                                    .text_color(if route.status < 400 {
                                        t.success
                                    } else {
                                        t.warning
                                    });
                                ui.text(format_args!("{} ms", route.delay_ms))
                                    .muted()
                                    .text_sm()
                                    .w(66);
                                tool(ui, I::ChevronRight, &it.name)
                            });
                        if go || r.clicked() {
                            open = Some(it.id.clone());
                        }
                    });
            }
            if self.active() {
                ui.text(tr("在环境菜单选择本地 Mock，然后点击发送。"))
                    .muted()
                    .text_sm();
            }
        });
        open
    }
}
pub(super) struct Draft {
    edited: bool,
    status: String,
    delay: String,
    json: bool,
    body: String,
    message: String,
    error: String,
}

// 本地地址只用于显示和发送，编辑路径时保留项目中的原始前缀。
pub(super) fn split_address(raw: &str) -> (&str, &str) {
    let raw = raw.trim();
    let head = raw.split(['?', '#']).next().unwrap_or("");
    let path = mock::request_path(head);
    let start = head.strip_suffix(path).unwrap_or(head).len();
    raw.split_at(start)
}

// 只沿用本地 HTTP 请求的端口，不修改环境，也不启动其他地址的监听。
fn local_port(m: &Manifest, item: &Item, ctx: &Context) -> Option<u16> {
    let origin = request_origin(m, item, ctx)?;
    let url = url::Url::parse(&origin).ok()?;
    if url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        url.port_or_known_default().filter(|port| *port != 0)
    } else {
        None
    }
}

// 绑定用例和原接口共享相同的方法与路径。
fn route_id(item: &Item) -> &str {
    if item.kind == "Case" && !item.snapshot && !item.operation_ref.is_empty() {
        &item.operation_ref
    } else {
        &item.id
    }
}

impl Draft {
    fn route(&self, item: &Item) -> Result<Route> {
        let status = self.status.trim().parse().map_err(|_| tr("无效的状态码"))?;
        let body = if self.json {
            serde_json::from_str(&self.body)
                .map_err(|e| translated!("JSON 格式错误 · {e}", "Invalid JSON · {e}"))?
        } else {
            Value::String(self.body.clone())
        };
        let mut route = Route::new(item, status, body);
        route.delay_ms = self
            .delay
            .trim()
            .parse()
            .map_err(|_| tr("延迟需为 0–60000 毫秒"))?;
        route.media_type = if self.json {
            "application/json"
        } else {
            "text/plain"
        }
        .into();
        Ok(route)
    }
    fn load(route: Route) -> Self {
        Self {
            edited: false,
            status: route.status.to_string(),
            delay: route.delay_ms.to_string(),
            json: route.is_json(),
            body: if route.is_json() {
                serde_json::to_string_pretty(&route.body).unwrap_or_default()
            } else {
                route.text()
            },
            message: String::new(),
            error: String::new(),
        }
    }
    fn render(&mut self, ui: &mut Ui<'_>, item: &Item, url: Option<&str>) -> Option<bool> {
        let mut edited = false;
        let mut save = None;
        let room = ui.available_width();
        let path = mock::request_path(&item.request.path);
        let configured = item.responses.iter().any(|r| r["mock"] == true);
        ui.column().fill().gap(6).children(|ui| {
            ui.row()
                .w_fill()
                .h(32)
                .gap(8)
                .items_center()
                .children(|ui| {
                    ui.text(tr("状态码")).text_sm().muted();
                    edited |= ui
                        .text_input(&mut self.status)
                        .w(62)
                        .aria_label(tr("Mock 状态码"))
                        .changed();
                    ui.text(tr("延迟")).text_sm().muted();
                    edited |= ui
                        .text_input(&mut self.delay)
                        .suffix("ms")
                        .w(85)
                        .aria_label(tr("Mock 延迟"))
                        .changed();
                    ui.spacer();
                    if self.json
                        && if room < 470. {
                            tool(ui, I::Code, tr("格式化"))
                        } else {
                            ui.button(tr("格式化")).small().ghost().clicked()
                        }
                    {
                        match serde_json::from_str::<Value>(&self.body)
                            .and_then(|v| serde_json::to_string_pretty(&v))
                        {
                            Ok(body) => {
                                self.body = body;
                                edited = true;
                            }
                            Err(e) => {
                                self.error =
                                    translated!("JSON 格式错误 · {e}", "Invalid JSON · {e}")
                            }
                        }
                    }
                    let was_json = self.json;
                    ui.segmented(&mut self.json)
                        .aria_label(tr("响应类型"))
                        .children(|s| {
                            s.item(true, "JSON");
                            s.item(false, tr("文本"));
                        });
                    edited |= was_json != self.json;
                });
            edited |= if self.json && self.body.len() <= 65536 {
                editor::mock_json_editor(ui, &mut self.body)
            } else {
                preferences::with_editor(ui, |ui| {
                    ui.textarea(&mut self.body)
                        .mono()
                        .w_fill()
                        .h_fill()
                        .aria_label(tr("Mock 响应正文"))
                        .changed()
                })
            };
            if edited {
                self.edited = true;
                self.message.clear();
                self.error.clear();
            }
            ui.row()
                .w_fill()
                .h(31)
                .gap(7)
                .items_center()
                .children(|ui| {
                    if !self.error.is_empty() {
                        let danger = ui.theme().danger;
                        ui.text(notice(&self.error))
                            .text_sm()
                            .text_color(danger)
                            .w_fill()
                            .truncate()
                            .tooltip(&self.error);
                    } else if let Some(url) = url
                        && configured
                    {
                        let preview = format!("{url}{path}");
                        ui.text(&preview)
                            .mono()
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate_middle()
                            .tooltip(&preview);
                        if tool(ui, I::Copy, tr("复制地址")) {
                            ui.copy_text(&preview);
                        }
                    } else {
                        let hint = if self.message.is_empty() {
                            tr("用虚构数据测试。保存的 Mock 随请求进入 Git。")
                        } else {
                            &self.message
                        };
                        ui.text(hint)
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate()
                            .tooltip(hint);
                    }
                    if configured && tool(ui, I::Trash, tr("移除 Mock")) {
                        save = Some(false);
                    }
                    if ui
                        .button(tr("保存 Mock"))
                        .small()
                        .primary()
                        .disabled(path.is_empty())
                        .clicked()
                    {
                        save = Some(true);
                    }
                });
        });
        save
    }
}
impl Page {
    pub(super) fn mock_dirty(&self) -> bool {
        self.mock_draft.as_ref().is_some_and(|draft| draft.edited)
    }
}

impl Desk {
    pub(super) fn mock_status(&self, ui: &mut Ui<'_>) -> bool {
        let mut t = ui.theme();
        if let Some(panel) = self.mock.as_ref().filter(|p| p.active()) {
            (t.secondary, t.secondary_foreground) = if t.is_dark() {
                (Color::hex(0x1e3630), Color::hex(0x79e0ac))
            } else {
                (t.surface.mix(t.success, 0.12), t.success)
            };
            return ui.with_theme(t, |ui| {
                ui.button(format_args!("●  Mock :{}", panel.port))
                    .aria_label(tr("Mock 运行中"))
                    .small()
                    .tooltip(&panel.url)
                    .clicked()
            });
        }
        if t.is_dark() {
            t.secondary = Color::hex(0x2a2e35);
            t.secondary_foreground = Color::hex(0xe7ebf0);
        }
        ui.with_theme(t, |ui| {
            ui.button("Mock")
                .small()
                .icon(I::Server)
                .tooltip(tr("本地 Mock"))
                .clicked()
        })
    }

    pub(super) fn open_mock_project(&mut self, ui: &mut Ui<'_>) {
        if self.mock.is_none() {
            let port =
                local_port(&self.ws.manifest, &self.current().item, &self.ctx).unwrap_or(8787);
            self.mock.get_or_insert_default().port = port.to_string();
        }
        ui.open_dialog("mock");
    }
    pub(super) fn mock_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(panel) = &mut self.mock else { return };
        let visible = ui.is_dialog_open("mock") && !ui.dialog_dismissed("mock");
        if !visible && !panel.active() {
            self.mock = None;
            return;
        }
        if let Err(e) = panel.refresh(&self.ws, ui) {
            self.message = e.clone();
            panel.error = e;
        }
        if !visible {
            return;
        }
        let mut open = None;
        let width = (ui.window_size().0 - 48.).min(760.);
        ui.dialog("mock")
            .panel(|s| s.w(width).p(18))
            .children(|ui| {
                open = panel.render(ui);
            });
        if let Some(id) = open {
            match self.ws.resolve_saved(&id) {
                Ok(item) => {
                    ui.close_dialog("mock");
                    self.git.leave_diff();
                    self.git.full = false;
                    self.open(item, false);
                    self.page().panel = TAB;
                    ui.request_repaint();
                }
                Err(e) => panel.error = e,
            }
        }
    }

    pub(super) fn capture_mock(&mut self, ui: &mut Ui<'_>) {
        let page = self.page();
        let Some(res) = &page.res else { return };
        match Route::capture(&page.item, res) {
            Ok(route) => {
                let mut draft = Draft::load(route);
                draft.edited = true;
                draft.message = tr("已载入响应。保存到请求将替换原 Mock。").into();
                page.mock_draft = Some(Box::new(draft));
                page.panel = TAB;
                ui.request_repaint();
            }
            Err(e) => self.message = e,
        }
    }

    pub(super) fn mock_editor(&mut self, ui: &mut Ui<'_>) {
        let mut draft = if let Some(draft) = self.pages[self.active].mock_draft.take() {
            draft
        } else {
            let item = &self.current().item;
            let mut error = String::new();
            let saved = Route::saved(item).unwrap_or_else(|e| {
                error = e;
                None
            });
            let route = saved
                .or_else(|| Route::example(item))
                .or_else(|| {
                    if route_id(item) == item.id {
                        return None;
                    }
                    let parent = self.ws.read_item(&item.operation_ref).ok()?;
                    Route::saved(&parent)
                        .ok()
                        .flatten()
                        .or_else(|| Route::example(&parent))
                })
                .unwrap_or_else(|| Route::new(item, 200, json!({"code":0,"data":{}})));
            let mut draft = Draft::load(route);
            draft.error = error;
            Box::new(draft)
        };
        let url = self.mock.as_ref().and_then(|p| p.url());
        let action = draft.render(ui, &self.current().item, url);
        self.page().mock_draft = Some(draft);
        if let Some(save) = action {
            self.apply_mock(save);
            ui.request_repaint();
        }
    }

    pub(super) fn apply_mock(&mut self, save: bool) {
        let Some(mut draft) = self.page().mock_draft.take() else {
            return;
        };
        match self.save_mock(&draft, save) {
            Ok(()) => {
                draft.edited = false;
                draft.error.clear();
                draft.message.clear();
            }
            Err(e) => draft.error = e,
        }
        self.page().mock_draft = Some(draft);
    }

    fn save_mock(&mut self, draft: &Draft, save: bool) -> Result<()> {
        self.writable()?;
        let item = &self.current().item;
        if save
            && route_id(item) != item.id
            && Route::saved(&self.ws.read_item(&item.operation_ref)?)?.is_some()
        {
            return Err(tr("此用例共用原接口的 Mock，请在原接口修改。").into());
        }
        let page = self.page();
        if save {
            draft.route(&page.item)?.save(&mut page.item)?;
        } else {
            page.item.responses.retain(|r| r["mock"] != true);
        }
        page.dirty = true;
        page.schedule = Schedule::Requested;
        Ok(())
    }

    // 本地服务按方法和路径匹配。只发送路由参数，隔离真实环境的脚本、鉴权、代理和文件。
    pub(super) fn mock_plan(&self) -> Result<Plan> {
        let url = self
            .mock
            .as_ref()
            .and_then(|p| p.url())
            .ok_or(tr("本地 Mock 已停止，请启动服务或切换环境。"))?;
        if let Some(panel) = &self.mock {
            if !panel.error.is_empty() {
                return Err(panel.error.clone());
            }
            if panel.loading.is_some() || panel.version != Some(self.ws.catalog_version()) {
                return Err(tr("正在更新 Mock，请稍后发送").into());
            }
        }
        let current = self.current();
        let h = &current.item.request;
        let path = mock::request_path(&h.path);
        if !path.starts_with('/') {
            return Err(tr("请先填写请求地址").into());
        }
        let mut doc = Item::new(&current.item.name, &h.method, &format!("{url}{path}"));
        let raw = h.path.split('#').next().unwrap_or("");
        if let Some((_, q)) = raw.split_once('?') {
            doc.request.path.push('?');
            doc.request.path.push_str(q);
        }
        doc.request.params = h.params.clone();
        doc.request.param_types = h.param_types.clone();
        doc.request.query = h.query.clone();
        doc.request.follow = false;
        doc.request.timeout_ms = current.time.parse().map_err(|_| tr("超时请填写毫秒数"))?;
        doc.assert = serde_json::from_str(&current.rule_text).map_err(|e| e.to_string())?;
        prepare(&Manifest::new("Mock"), &doc, &Context::default())
    }
}

#[cfg(test)]
#[test]
fn local_mock_reuses_unchanged_responses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/orbit-books");
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_indexed(&root, dir.path()).unwrap();
    let (first, _) = collect(ws.clone(), None).unwrap();
    let cached = Arc::new(first);
    let (next, _) = collect(ws, Some(cached.clone())).unwrap();
    assert_eq!(next.rules.len(), 64);
    for (id, rule) in &next.rules {
        assert!(Arc::ptr_eq(rule, &cached.rules[id]));
    }
}
