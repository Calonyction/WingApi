//! 只在发送失败于变量解析时打开。保存后走原发送入口，保留上传确认与权限检查。
use super::*;

struct Entry {
    key: String,
    git: String,
    local: String,
}

pub(super) struct Prompt {
    doc: Item,
    ctx: Context,
    manifest: Manifest,
    output: Option<PathBuf>,
    rows: Vec<Entry>,
    share: bool,
    rerun: bool,
    error: String,
}

impl Desk {
    pub(super) fn prompt_missing(
        &mut self,
        ui: &mut Ui<'_>,
        output: Option<PathBuf>,
        keys: Vec<String>,
        rerun: bool,
    ) -> Result<()> {
        let doc = self.current().edits()?;
        self.missing = Some(Box::new(Prompt {
            doc,
            ctx: self.ctx.clone(),
            manifest: self.ws.manifest.clone(),
            output,
            rows: keys
                .into_iter()
                .map(|key| Entry {
                    key,
                    git: String::new(),
                    local: String::new(),
                })
                .collect(),
            rerun,
            share: false,
            error: String::new(),
        }));
        ui.open_dialog("missing");
        Ok(())
    }

    fn fill(&mut self, prompt: &Prompt) -> Result<()> {
        self.writable()?;
        self.ws.current("")?;
        if self.current().edits()? != prompt.doc
            || self.ctx != prompt.ctx
            || self.ws.manifest != prompt.manifest
            || self.current().job.is_some()
        {
            return Err(tr("当前请求、环境或项目已变化，请重新发送").into());
        }
        let env = &self.ctx.environment;
        let scope = wingapi_app::hooks::env_key(env);
        let mut local = self.ctx.local.clone();
        let mut manifest = self.ws.manifest.clone();
        for row in &prompt.rows {
            if prompt.share && !row.git.is_empty() {
                let values = manifest.environments.get_mut(env).ok_or(tr("无环境"))?;
                values.insert(row.key.clone(), row.git.clone());
            } else if row.local.is_empty() {
                return Err(tr("请补齐变量").into());
            }
            if local
                .disabled
                .get(&scope)
                .is_some_and(|keys| keys.contains(&row.key))
            {
                return Err(tr("变量已停用，请先在环境管理中启用").into());
            }
            if !row.local.is_empty() {
                local
                    .values
                    .entry(scope.clone())
                    .or_default()
                    .insert(row.key.clone(), row.local.clone());
            }
        }
        if manifest != self.ws.manifest {
            self.ws.update_variables(manifest, true)?;
            self.git.changed();
        }
        if local != self.ctx.local {
            self.ctx.local = local;
            self.vault.save(&self.ctx.local);
        }
        self.saved_dirty = true;
        Ok(())
    }

    pub(super) fn missing_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(mut p) = self.missing.take() else {
            return;
        };
        if !ui.is_dialog_open("missing") || ui.dialog_dismissed("missing") {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        let n = p.rows.len();
        let env = if p.ctx.environment.is_empty() {
            tr("无环境")
        } else {
            &p.ctx.environment
        };
        let title = translated!("缺少 {n} 个变量 · {env}", "{n} missing variables · {env}");
        ui.dialog("missing").title(title).children(|ui| {
            let t = ui.theme();
            let can_share = !p.ctx.environment.is_empty();
            if p.rerun {
                ui.text(tr("前置脚本已运行。继续将重新执行脚本。"))
                    .text_sm()
                    .text_color(t.warning);
            }
            if can_share {
                ui.checkbox(&mut p.share, tr("允许填写 Git 值（团队共享）"));
            }
            ui.text(tr("本地值优先，仅保存在本机。密钥请填本地值。"))
                .muted()
                .text_sm()
                .w_fill();
            ui.row().w_fill().gap(8).children(|ui| {
                ui.text(tr("变量名")).text_sm().muted().w(108);
                if p.share {
                    ui.text(tr("Git 值")).muted().text_sm().w_fill();
                }
                ui.text(tr("本地值")).text_sm().muted().w_fill();
            });
            ui.list(n)
                .row_height(40)
                .h(n.min(6) as f32 * 40.)
                .show(|ui, i| {
                    let row = &mut p.rows[i];
                    ui.row().items_center().fill().gap(8).children(|ui| {
                        ui.text(&row.key).mono().w(108).truncate().tooltip(&row.key);
                        if p.share {
                            ui.text_input(&mut row.git)
                                .aria_label(format!("Git · {}", row.key))
                                .w_fill();
                        }
                        let edit = ui
                            .text_input(&mut row.local)
                            .aria_label(format!("{} · {}", tr("本地值"), row.key))
                            .w_fill();
                        if secret(&row.key) {
                            edit.password();
                        }
                    });
                });
            if !p.error.is_empty() {
                ui.text(notice(&p.error)).text_color(t.danger).w_fill();
            }
            let complete = p
                .rows
                .iter()
                .all(|r| !r.local.is_empty() || (p.share && !r.git.is_empty()));
            ui.row().items_center().w_fill().gap(8).children(|ui| {
                ui.spacer();
                cancel = ui.button(tr("取消")).ghost().clicked();
                save = ui
                    .button(if p.rerun {
                        tr("保存并重新运行")
                    } else {
                        tr("保存并发送")
                    })
                    .primary()
                    .disabled(!complete)
                    .clicked();
            });
        });
        if save {
            match self.fill(&p) {
                Ok(()) => {
                    ui.close_dialog("missing");
                    let result = self.send(ui, p.output);
                    self.report(result);
                    return;
                }
                Err(e) => p.error = e,
            }
        }
        if cancel {
            ui.close_dialog("missing");
        } else {
            self.missing = Some(p);
        }
    }
}
