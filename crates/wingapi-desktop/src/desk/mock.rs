//! Mock 只在手动启动时发布。编辑器中未应用的内容和正在服务的快照相互独立。
use super::*;
use std::collections::BTreeMap;
use wingapi_app::mock::{self, Route, Server};

#[derive(Default)]
pub(super) struct Panel {
    server: Option<Server>,
    routes: BTreeMap<String, Route>,
    draft: Option<Draft>,
}

struct Draft {
    id: String,
    status: String,
    delay: String,
    port: String,
    json: bool,
    body: String,
    message: String,
    error: String,
}

impl Draft {
    fn route(&self, item: &Item) -> Result<Route> {
        if item.id != self.id {
            return Err(tr("当前请求已变更，请重新打开 Mock").into());
        }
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
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Panel {
    pub(super) fn active(&self) -> bool {
        self.server.is_some()
    }

    pub(super) fn url(&self) -> Option<String> {
        self.server.as_ref().map(Server::url)
    }

    pub(super) fn button(&self, ui: &mut Ui<'_>) -> bool {
        if let Some(url) = self.url() {
            ui.button(tr("Mock 运行中"))
                .small()
                .icon(I::Play)
                .tooltip(url)
                .clicked()
        } else {
            false
        }
    }
    fn publish(&mut self, id: &str, route: Route, port: u16) -> Result<()> {
        let mut table = mock::Router::default();
        for (key, old) in &self.routes {
            if key != id {
                old.add(&mut table)?
            }
        }
        route.add(&mut table)?;
        if let Some(server) = &self.server {
            server.replace(table)?
        } else {
            self.server = Some(mock::start(table, port)?)
        }
        self.routes.insert(id.into(), route);
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop()
        }
        self.routes.clear();
    }
    fn load(&mut self, page: &mut Page, capture: bool) {
        let item = &mut page.item;
        let mut message = String::new();
        let mut error = String::new();
        let saved = Route::saved(item).unwrap_or_else(|e| {
            error = e;
            None
        });
        let route = if capture && let Some(res) = &page.res {
            let Ok(route) = Route::capture(item, res) else {
                return;
            };
            if saved.is_some() {
                message = tr("已载入响应。保存到请求将替换原 Mock。").into()
            } else {
                match route.save(item) {
                    Ok(()) => {
                        page.dirty = true;
                        message = tr("已存入请求草稿，请检查正文后保存请求。").into()
                    }
                    Err(e) => error = e,
                }
            }
            route
        } else {
            self.routes
                .get(&item.id)
                .cloned()
                .or(saved)
                .or_else(|| Route::example(item))
                .unwrap_or_else(|| Route::new(item, 200, json!({"code":0,"data":{}})))
        };
        self.draft = Some(Draft {
            id: item.id.clone(),
            status: route.status.to_string(),
            delay: route.delay_ms.to_string(),
            port: "0".into(),
            json: route.is_json(),
            body: if route.is_json() {
                serde_json::to_string_pretty(&route.body).unwrap_or_default()
            } else {
                route.text()
            },
            message,
            error,
        });
    }
    pub(super) fn render(&mut self, ui: &mut Ui<'_>, page: &mut Page, inline: bool) {
        if inline && self.draft.is_none() {
            self.load(page, false);
        }
        let Some(mut draft) = self.draft.take() else {
            return;
        };
        let mut close = false;
        let mut changed = false;
        let column = ui.column().w_fill().gap(10);
        let column = if inline { column.h_fill() } else { column };
        column.children(|ui| {
            let t = ui.theme();
            let item = &mut page.item;
            let path = mock::request_path(&item.request.path);
            ui.row()
                .w_fill()
                .h(27)
                .items_center()
                .gap(8)
                .children(|ui| {
                    ui.text(&item.request.method)
                        .text_color(method_color(t, &item.request.method))
                        .font_semibold();
                    ui.text(if path.is_empty() {
                        tr("请先填写请求地址")
                    } else {
                        path
                    })
                    .truncate()
                    .w_fill();
                    if let Some(server) = &self.server
                        && let Some(active) = self.routes.get(&item.id)
                        && ui
                            .button(tr("复制地址"))
                            .small()
                            .icon(I::Copy)
                            .ghost()
                            .clicked()
                    {
                        ui.copy_text(format!("{}{}", server.url(), active.path));
                        draft.message = tr("已复制 Mock 地址").into();
                    }
                });
            if let Some(server) = &self.server {
                let (count, hits, misses) = server.counts();
                let url = server.url();
                ui.row()
                    .w_fill()
                    .h(30)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        ui.text(url).text_color(t.success).font_medium();
                        ui.text(translated!(
                            "{count} 条 · 命中 {hits} · 未匹配 {misses}",
                            "{count} routes · {hits} hits · {misses} misses"
                        ))
                        .text_sm()
                        .muted()
                        .truncate()
                        .w_fill();
                        if ui.button(tr("停止")).small().danger().clicked() {
                            self.stop();
                            draft.message = tr("已停止本地 Mock").into();
                            draft.error.clear();
                        }
                    });
                ui.request_repaint_after(std::time::Duration::from_secs(1));
            } else {
                ui.text(tr("仅监听 127.0.0.1，端口填 0 自动分配。"))
                    .muted()
                    .text_sm();
            }
            line(ui);
            ui.row()
                .w_fill()
                .h(34)
                .gap(7)
                .items_center()
                .children(|ui| {
                    ui.text(tr("状态码")).muted().text_sm();
                    ui.text_input(&mut draft.status)
                        .aria_label(tr("Mock 状态码"))
                        .w(64)
                        .small();
                    ui.text(tr("延迟 ms")).muted().text_sm();
                    ui.text_input(&mut draft.delay)
                        .aria_label(tr("Mock 延迟"))
                        .w(72)
                        .small();
                    if self.server.is_none() {
                        ui.text(tr("端口")).muted().text_sm();
                        ui.text_input(&mut draft.port)
                            .aria_label(tr("Mock 端口"))
                            .w(72)
                            .small();
                    }
                });
            ui.row().w_fill().h(28).items_center().children(|ui| {
                ui.text(tr("响应正文")).font_medium();
                ui.spacer();
                ui.segmented(&mut draft.json)
                    .aria_label(tr("响应类型"))
                    .children(|s| {
                        s.item(true, "JSON");
                        s.item(false, tr("文本"));
                    });
            });
            let height = if inline {
                cpui::Sizing::FILL
            } else {
                cpui::Sizing::Fixed((ui.window_size().1 - 390.).clamp(80., 238.))
            };
            preferences::with_editor(ui, |ui| {
                ui.textarea(&mut draft.body)
                    .mono()
                    .w_fill()
                    .h(height)
                    .aria_label(tr("Mock 响应正文"));
            });
            if !draft.error.is_empty() {
                ui.text(notice(&draft.error))
                    .text_color(t.danger)
                    .text_sm()
                    .truncate()
                    .w_fill();
            } else {
                ui.text(if draft.message.is_empty() {
                    tr("用虚构数据测试。保存的 Mock 随请求进入 Git。")
                } else {
                    &draft.message
                })
                .text_sm()
                .muted()
                .truncate()
                .w_fill();
            }
            ui.row()
                .w_fill()
                .h(34)
                .gap(8)
                .items_center()
                .children(|ui| {
                    if item.responses.iter().any(|r| r["mock"] == true)
                        && ui.button(tr("移除 Mock")).small().ghost().clicked()
                    {
                        item.responses.retain(|r| r["mock"] != true);
                        changed = true;
                        draft.error.clear();
                        draft.message = tr("已从草稿移除，运行中的版本保持不变。").into();
                    }
                    ui.spacer();
                    close = !inline && ui.button(tr("关闭")).ghost().clicked();
                    variables::badge(ui, variables::Storage::Shared);
                    let save = ui.button(tr("保存到请求")).clicked();
                    let label = if self.server.is_none() {
                        tr("启动 Mock")
                    } else if self.routes.contains_key(&item.id) {
                        tr("更新 Mock")
                    } else {
                        tr("添加路由")
                    };
                    variables::badge(ui, variables::Storage::Project);
                    let publish = ui.button(label).primary().clicked();
                    if save || publish {
                        let result = draft.route(item).and_then(|route| {
                            if save {
                                route.save(item)?;
                                changed = true;
                                draft.message = tr("已存入请求草稿，请检查正文后保存请求。").into();
                            } else {
                                let port = draft
                                    .port
                                    .trim()
                                    .parse()
                                    .map_err(|_| tr("端口需为 0–65535"))?;
                                self.publish(&item.id, route, port)?;
                                draft.message = tr("本地 Mock 已生效，真实环境保持不变。").into();
                            }
                            Ok(())
                        });
                        draft.error = result.err().unwrap_or_default();
                    }
                });
        });
        if changed {
            page.dirty = true;
            // 扩展页不经过工作区的自动保存逻辑，避免旧写入完成时清除新修改。
            if page.schedule == Schedule::Writing {
                page.schedule = Schedule::Idle;
            }
        }
        if close {
            ui.close_dialog("mock")
        } else {
            self.draft = Some(draft)
        }
    }
}

impl Desk {
    pub(super) fn open_mock(&mut self, ui: &mut Ui<'_>, capture: bool) {
        if !self.preferences.extensions.mock {
            return;
        }
        let panel = self.extensions.mock.get_or_insert_default();
        panel.load(&mut self.pages[self.active], capture);
        if panel.draft.is_some() {
            ui.open_dialog("mock");
        }
    }

    pub(super) fn mock_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(panel) = &mut self.extensions.mock else {
            return;
        };
        if !ui.is_dialog_open("mock") || ui.dialog_dismissed("mock") {
            panel.draft = None;
            if !panel.active() {
                self.extensions.mock = None;
            }
            return;
        }
        ui.dialog("mock").title(tr("本地 Mock")).children(|ui| {
            panel.render(ui, &mut self.pages[self.active], false);
        });
    }
}
