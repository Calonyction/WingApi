use super::*;

impl Panel {
    pub(super) fn ask(&mut self, prompt: Prompt) {
        self.prompt = prompt;
        self.text.clear();
        self.extra.clear();
        if prompt == Prompt::Remote {
            self.text = "origin".into()
        }
    }
    pub(in crate::desk) fn dialog(&mut self, ui: &mut Ui<'_>) {
        if self.prompt == Prompt::None {
            if self.active_task.is_none() && !self.queue.is_empty() {
                ui.request_repaint()
            }
            return;
        }
        if !ui.is_dialog_open("git-window") {
            ui.open_dialog("git-window")
        }
        let muted = dim(ui.theme());
        let mut close = false;
        let mut next = None;
        let mut label = tr("确认");
        let title = match self.prompt {
            Prompt::Init => tr("初始化 Git 仓库"),
            Prompt::Clone => tr("克隆仓库"),
            Prompt::Branch => tr("分支"),
            Prompt::Stashes => tr("储藏"),
            Prompt::Review => tr("核对 Git 操作"),
            Prompt::Generate => tr("生成提交说明"),
            Prompt::Remote => tr("添加远端"),
            Prompt::Error => tr("Git 提示"),
            Prompt::None => return,
        };
        ui.dialog("git-window").title(title).children(|ui| {
            let h = (ui.window_size().1 - 270.).clamp(130., 340.);
            match self.prompt {
                Prompt::Init => {
                    ui.text(tr("在当前项目创建 main 分支。文件仍留在工作区。"))
                        .text_sm();
                    ui.text(self.root.display()).truncate().w_fill().muted();
                    label = tr("初始化");
                }
                Prompt::Clone | Prompt::Remote => {
                    let clone = self.prompt == Prompt::Clone;
                    ui.text(tr("仅连接你信任的仓库，沿用系统 Git 凭据。"))
                        .muted()
                        .text_sm();
                    let (first, second) = if clone {
                        (tr("远端 URL 或本地仓库绝对路径"), tr("新目录的绝对路径"))
                    } else {
                        (tr("远端名称"), tr("SSH、HTTPS 或本地绝对路径"))
                    };
                    ui.text_input(&mut self.text)
                        .w_fill()
                        .placeholder(first)
                        .aria_label(first);
                    ui.text_input(&mut self.extra)
                        .w_fill()
                        .placeholder(second)
                        .aria_label(second);
                    label = if clone { tr("克隆") } else { tr("预览") };
                }
                Prompt::Branch => {
                    ui.text(translated!(
                        "当前分支  {}",
                        "Current branch  {}",
                        self.status.branch
                    ))
                    .text_sm()
                    .muted();
                    ui.text_input(&mut self.text)
                        .w_fill()
                        .placeholder(tr("输入分支名称"))
                        .aria_label(tr("新分支名"));
                    let n = self.refs.local.len();
                    ui.list(n + self.refs.remote.len())
                        .h(h.min(31. * (n + self.refs.remote.len()).max(2) as f32))
                        .row_height(31)
                        .show(|ui, i| {
                            let remote = i >= n;
                            let name = if remote {
                                &self.refs.remote[i - n]
                            } else {
                                &self.refs.local[i]
                            };
                            let current = !remote && name == &self.status.branch;
                            ui.row().fill().gap(3).items_center().children(|ui| {
                                ui.icon(if current {
                                    I::Check
                                } else if remote {
                                    I::Globe
                                } else {
                                    I::GitBranch
                                })
                                .size(14)
                                .text_color(muted);
                                ui.text(name).truncate().w_fill().tooltip(name);
                                if !current {
                                    for (text, a) in [
                                        (tr("切换"), Action::Switch(name.clone())),
                                        (tr("合并"), Action::Merge(name.clone())),
                                        (tr("变基"), Action::Rebase(name.clone())),
                                    ] {
                                        if ui.button(text).small().ghost().clicked() {
                                            next = Some(Task::Review(a))
                                        }
                                    }
                                    if !remote && tool(ui, I::Trash, tr("删除已合并分支")) {
                                        next = Some(Task::Review(Action::Delete(name.clone())))
                                    }
                                }
                            });
                        });
                    label = tr("创建并切换");
                }
                Prompt::Stashes => {
                    ui.text_input(&mut self.text)
                        .w_fill()
                        .placeholder(tr("储藏说明（可选）"))
                        .aria_label(tr("储藏说明"));
                    ui.list(self.refs.stashes.len())
                        .h(h.min(32. * self.refs.stashes.len().max(1) as f32))
                        .row_height(32)
                        .show(|ui, i| {
                            let (hash, name) = &self.refs.stashes[i];
                            ui.row().fill().items_center().gap(4).children(|ui| {
                                ui.text(name).truncate().w_fill().tooltip(name);
                                if ui.button(tr("恢复")).small().clicked() {
                                    next = Some(Task::Review(Action::ApplyStash(hash.clone())))
                                }
                                if tool(ui, I::Trash, tr("删除储藏")) {
                                    next = Some(Task::Review(Action::DropStash(hash.clone())))
                                }
                            });
                        });
                    label = tr("储藏当前修改");
                }
                Prompt::Generate => {
                    ui.text(tr("留空生成本地摘要。填写 Ollama 模型名可用 AI 起草。"))
                        .text_sm()
                        .muted();
                    ui.text_input(&mut self.text)
                        .w_fill()
                        .placeholder(tr("可选 · 已安装的本地模型名称"))
                        .aria_label(tr("模型名称"));
                    ui.text(tr("只提供文件类别和数量，结果写入说明框，不自动提交。"))
                        .text_sm()
                        .muted();
                    label = tr("生成草稿")
                }
                Prompt::Error | Prompt::Review => {
                    let text = if let Some(review) = &self.review {
                        label = match &review.action {
                            Action::Push(_) => tr("确认推送"),
                            Action::Pull(_) => tr("获取并预览"),
                            Action::Fetch(_) => tr("确认获取"),
                            Action::Commit { .. } => tr("确认提交"),
                            Action::Merge(_) => tr("确认合并"),
                            Action::Rebase(_) => tr("确认变基"),
                            Action::Switch(_) => tr("确认切换"),
                            Action::Rollback(_) => tr("确认回滚"),
                            Action::Restore(..) => tr("恢复到工作区"),
                            Action::Abort => tr("确认中止"),
                            Action::Resolve { .. } => tr("保存并暂存"),
                            Action::DropStash(_) | Action::Delete(_) => tr("确认删除"),
                            _ => tr("确认执行"),
                        };
                        &review.summary
                    } else {
                        &self.error
                    };
                    ui.column()
                        .w_fill()
                        .h(h.min((text.lines().count() as f32 * 24. + 80.).max(132.)))
                        .children(|ui| panels::code(ui, text, 470., false))
                }
                Prompt::None => {}
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.spacer();
                close = ui
                    .button(if self.prompt == Prompt::Error {
                        tr("关闭")
                    } else {
                        tr("取消")
                    })
                    .ghost()
                    .clicked();
                if self.prompt != Prompt::Error && ui.button(label).primary().clicked() {
                    let s = self.text.trim().to_string();
                    let extra = self.extra.trim().to_string();
                    next = match self.prompt {
                        Prompt::Init => Some(Task::Init),
                        Prompt::Clone => Some(Task::Clone(s, PathBuf::from(extra))),
                        Prompt::Remote => Some(Task::Review(Action::Remote(s, extra))),
                        Prompt::Branch => Some(Task::Review(Action::Create(s))),
                        Prompt::Stashes => Some(Task::Review(Action::Stash(s))),
                        Prompt::Generate => Some(Task::Suggest(self.chosen(), s)),
                        Prompt::Review => self.review.take().map(Task::Apply),
                        _ => None,
                    }
                }
            });
        });
        if close || next.is_some() || ui.dialog_dismissed("git-window") {
            ui.close_dialog("git-window");
            self.prompt = Prompt::None;
            self.review = None;
            if let Some(next) = next {
                self.queue(next)
            }
            ui.request_repaint()
        }
    }
}
