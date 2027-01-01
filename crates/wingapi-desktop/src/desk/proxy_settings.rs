//! 代理规则仅保存在应用设置目录。全局规则共享，环境规则按工作区隔离。
use super::*;
use preferences::{group, row};
use proxy::{Config, Mode, Route, Routes};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default, Serialize, Deserialize)]
struct File {
    global: Config,
    projects: BTreeMap<String, BTreeMap<String, Config>>,
}
impl File {
    fn read(dir: &Path) -> Result<Self> {
        let path = dir.join("proxy.json");
        if !path.try_exists().map_err(|_| "无法读取代理设置")? {
            return Ok(Self::default());
        }
        serde_json::from_str(&read_text(&path)?)
            .map_err(|_| "代理设置文件损坏，请检查 proxy.json".into())
    }
}

pub(super) fn load(dir: &Path, ws: &Workspace) -> Routes {
    let mut routes = BTreeMap::new();
    let mut file = match File::read(dir) {
        Ok(file) => file,
        // 文件损坏时阻止发送，避免无提示地回退到直连。
        Err(_) => File {
            global: Config {
                mode: Mode::Custom,
                ..Default::default()
            },
            ..Default::default()
        },
    };
    if let Some(overrides) = file.projects.remove(&ws.local_key()) {
        for (name, c) in overrides {
            routes.insert(name, Arc::new(Route::new(c)));
        }
    }
    routes.insert(String::new(), Arc::new(Route::new(file.global)));
    Arc::new(routes)
}

#[derive(Default)]
pub(super) struct Editor {
    scope: String,
    inherit: bool,
    config: Config,
    dirty: bool,
    error: String,
}

impl Editor {
    pub fn open(ctx: &Context, scope: String) -> Self {
        let active = ctx.proxies.get(&scope);
        let config = active.map(|r| r.config().clone()).unwrap_or_default();
        let error = config.validate().err().unwrap_or_default();
        Self {
            inherit: !scope.is_empty() && active.is_none(),
            scope,
            config,
            error,
            ..Default::default()
        }
    }
    pub fn reset(&mut self) {
        self.inherit = !self.scope.is_empty();
        self.config = Config::default();
        self.dirty = true;
        self.error.clear();
    }
    fn save(&mut self, desk: &mut Desk) -> Result<()> {
        let mut file = File::read(&desk.dir)?;
        let mut c = self.config.clone();
        if self.inherit || c.mode != Mode::Custom {
            c = Config {
                mode: c.mode,
                ..Default::default()
            };
        } else if !c.auth {
            c.username.clear();
            c.password.clear();
        }
        if !self.inherit {
            c.validate()?;
        }
        if self.scope.is_empty() {
            file.global = c.clone();
        } else {
            let rules = file.projects.entry(desk.ws.local_key()).or_default();
            if self.inherit {
                rules.remove(&self.scope);
            } else {
                rules.insert(self.scope.clone(), c.clone());
            }
        }
        let text = serde_json::to_string_pretty(&file).map_err(|_| "代理设置保存失败")?;
        atomic(&desk.dir.join("proxy.json"), &text)?;
        let routes = Arc::make_mut(&mut desk.ctx.proxies);
        if self.inherit {
            routes.remove(&self.scope);
        } else {
            routes.insert(self.scope.clone(), Arc::new(Route::new(c)));
        }
        *self = Self::open(&desk.ctx, self.scope.clone());
        Ok(())
    }
    pub fn apply(&mut self, desk: &mut Desk) -> bool {
        if self.dirty
            && let Err(e) = self.save(desk)
        {
            self.error = e;
            return false;
        }
        true
    }
    pub fn show(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        let mut options = vec![(String::new(), tr("全局默认").to_owned())];
        for env in desk.ws.manifest.environments.keys() {
            let label = if env == &desk.ctx.environment {
                format!("{} · {}", env, tr("当前环境"))
            } else {
                env.clone()
            };
            options.push((env.clone(), label));
        }
        let mut changed = false;
        group(ui, "适用范围", |ui| {
            row(
                ui,
                "代理设置",
                tr("环境规则仅对当前项目生效"),
                |ui| {
                    let mut scope = self.scope.clone();
                    if ui
                        .select(&mut scope, &options)
                        .w(210)
                        .aria_label(tr("代理范围"))
                        .changed()
                        && self.apply(desk)
                    {
                        *self = Self::open(&desk.ctx, scope);
                    }
                },
            );
            if !self.scope.is_empty() {
                line(ui);
                row(ui, "继承全局设置", "", |ui| {
                    changed |= ui
                        .switch(&mut self.inherit, "")
                        .aria_label(tr("继承全局设置"))
                        .changed();
                });
            }
        });
        if self.inherit {
            let global = desk
                .ctx
                .proxies
                .get("")
                .map(|r| r.config().mode)
                .unwrap_or_default();
            ui.text(format!("{} · {}", tr("全局默认"), label(global)))
                .muted();
        } else {
            let c = &mut self.config;
            group(ui, "发送 HTTP 请求", |ui| {
                row(ui, "代理模式", "", |ui| {
                    let before = c.mode;
                    ui.segmented(&mut c.mode)
                        .aria_label(tr("代理模式"))
                        .children(|s| {
                            for mode in
                                [Mode::Direct, Mode::System, Mode::Environment, Mode::Custom]
                            {
                                s.item(mode, label(mode));
                            }
                        });
                    changed |= before != c.mode;
                });
                if c.mode == Mode::Custom {
                    line(ui);
                    row(ui, "请求协议", "", |ui| {
                        changed |= ui.checkbox(&mut c.http, "HTTP").changed();
                        changed |= ui.checkbox(&mut c.https, "HTTPS").changed();
                    });
                    line(ui);
                    row(ui, "代理服务器", "", |ui| {
                        changed |= ui
                            .text_input(&mut c.server)
                            .w(340)
                            .placeholder("http://127.0.0.1:8080")
                            .aria_label(tr("代理服务器"))
                            .changed();
                    });
                    line(ui);
                    row(
                        ui,
                        "绕过代理",
                        tr("用逗号分隔域名、IP 或 CIDR"),
                        |ui| {
                            changed |= ui
                                .text_input(&mut c.bypass)
                                .w(340)
                                .placeholder("localhost, 127.0.0.1, *.example.com")
                                .aria_label(tr("绕过代理"))
                                .changed();
                        },
                    );
                }
            });
            if c.mode == Mode::Custom {
                group(ui, "代理认证", |ui| {
                    row(
                        ui,
                        "Basic",
                        tr("密码仅在当前会话有效，不写入磁盘"),
                        |ui| {
                            changed |= ui
                                .switch(&mut c.auth, "")
                                .aria_label(tr("代理认证"))
                                .changed();
                        },
                    );
                    if c.auth {
                        line(ui);
                        ui.row()
                            .w_fill()
                            .h(52)
                            .items_center()
                            .gap(12)
                            .children(|ui| {
                                changed |= ui
                                    .text_input(&mut c.username)
                                    .w_fill()
                                    .placeholder(tr("用户名"))
                                    .aria_label(tr("代理用户名"))
                                    .changed();
                                changed |= ui
                                    .text_input(&mut c.password)
                                    .w_fill()
                                    .placeholder(tr("密码"))
                                    .aria_label(tr("代理密码"))
                                    .password()
                                    .changed();
                            });
                    }
                });
            } else {
                let hint = match c.mode {
                    Mode::System => {
                        tr("优先读取代理环境变量，其余使用 macOS 或 Windows 系统 HTTP 代理。")
                    }
                    Mode::Environment => "HTTP_PROXY · HTTPS_PROXY · ALL_PROXY · NO_PROXY",
                    _ => tr("请求直接连接目标服务，不读取系统代理和代理环境变量。"),
                };
                ui.text(hint).text_sm().muted().w_fill();
            }
        }
        if changed {
            self.dirty = true;
            self.error = if self.inherit {
                String::new()
            } else {
                self.config.validate().err().unwrap_or_default()
            };
        }
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            if !self.error.is_empty() {
                let danger = ui.theme().danger;
                ui.text(tr(&self.error))
                    .w_fill()
                    .text_sm()
                    .text_color(danger);
            } else {
                ui.text(tr("保存在本机，下一次请求生效"))
                    .text_sm()
                    .muted()
                    .w_fill();
            }
            if ui
                .button(tr("撤销更改"))
                .ghost()
                .disabled(!self.dirty)
                .clicked()
            {
                *self = Self::open(&desk.ctx, self.scope.clone());
            }
            if ui
                .button(tr("应用代理"))
                .primary()
                .disabled(!self.dirty)
                .clicked()
            {
                self.apply(desk);
            }
        });
    }
}
fn label(mode: Mode) -> &'static str {
    tr(match mode {
        Mode::Direct => "直连",
        Mode::System => "系统代理",
        Mode::Environment => "环境变量",
        Mode::Custom => "自定义代理",
    })
}
