use wingapi_app::hooks::{collection_key, folder_key};
use super::*;
use Popup::{
    Ai, Collection, Confirm, EditCollection, EditFolder, Import, Metadata, NewProject,
    Save, SaveCase, Settings,
};

pub(super) fn pretty(v: &impl Serialize) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}
pub(super) fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| translated!("JSON 格式错误 · {e}", "Invalid JSON · {e}"))
}

impl Form {
    fn read_fields(&mut self) -> Result<forms::Fields> {
        let fields = forms::Fields::load(self.kind, &self.text)?;
        if let Some(vars) = &mut self.vars {
            let doc: Value = decode(&self.text)?;
            let shared = serde_json::from_value(doc["variables"].clone())
                .map_err(|_| tr("请检查变量格式"))?;
            vars.update_shared(&shared)?;
        }
        Ok(fields)
    }

    pub(super) fn import_file(&mut self, path: PathBuf, wake: Waker) {
        if path.is_dir() {
            let include=self.include_steps;
            self.parse_background(move || {
                let (batch,_) = inspect_postman_directory(&path,include)?;
                let (summary,batch)=imports::report(batch);
                Ok(Preview::Report(summary,Box::new(batch)))
            },wake);
        } else {
            self.import_source(move || read_text(&path), wake);
        }
    }
    fn import_source(
        &mut self,
        source: impl FnOnce() -> Result<String> + Send + 'static,
        wake: Waker,
    ) {
        let include = self.include_steps;
        self.parse_background(move ||{
            let text=source()?;
            if curl::looks_like(&text) {return Ok(Preview::Curl(text));}
            let (summary, batch) = imports::preview(&text, include)?;
            Ok(Preview::Report(summary, Box::new(batch)))
        },wake);
    }
    pub(super) fn parse_background(&mut self, work: impl FnOnce()->Result<Preview>+Send+'static,wake:Waker){
        let (tx,rx)=mpsc::channel();
        self.parsing=Some(rx);
        self.error.clear();
        self.batch = None;
        self.text.clear();
        let task = std::thread::Builder::new()
            .name("wingapi-preview".into())
            .spawn(move || {
                let report = work();
                if tx.send(report).is_ok() {
                    wake.wake()
                }
            });
        if let Err(e) = task {
            self.error = e.to_string();
            self.parsing = None
        }
    }
    fn poll_preview(&mut self) {
        let Some(rx) = &self.parsing else { return };
        match rx.try_recv() {
            Ok(Ok(Preview::Report(summary, batch))) => {
                self.batch = Some(*batch);
                self.text = summary;
                self.info = tr("请核对接口、用例与未导入字段。确认前不会写入项目。").into()
            }
            Ok(Ok(Preview::Curl(s))) => self.text = s,
            Ok(Err(e)) => self.error = e,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = tr("导入预览中断").into(),
        }
        self.parsing = None
    }
}
impl Desk {
    pub(super) fn popup(&mut self, ui: &mut Ui<'_>, kind: Popup) {
        if kind == Save && self.current().panel == mock::TAB && self.current().mock_dirty() {
            self.apply_mock(true);
            return;
        }
        if kind==Save && self.current().panel==docs::TAB && self.current().doc.is_some() && self.ws.item_path(&self.current().item.id).is_some() {
            self.save_doc();
            return;
        }
        let d = &self.current().item;
        let mut f = Form {
            kind,
            ..Default::default()
        };
        match kind {
            Save | SaveCase => {
                f.col = d.service.clone();
                f.folder = d.folder.clone();
                let parent_id = if d.kind == "Case" {
                    &d.operation_ref
                } else {
                    &d.id
                };
                if kind == SaveCase
                    && let Some(op) = self
                        .ws
                        .items
                        .iter()
                        .find(|op| op.kind == "Operation" && !op.deleted && op.id == *parent_id)
                {
                    f.case_parent = Some((op.request.method.clone(), op.name.clone()));
                    f.focus_name = true;
                    f.col = op.service.clone();
                    f.folder = op.folder.clone();
                    let names: BTreeSet<_> = self
                        .ws
                        .items
                        .iter()
                        .filter(|i| !i.deleted && i.kind == "Case" && i.operation_ref == op.id)
                        .map(|i| i.name.as_str())
                        .collect();
                    let mut n = 1;
                    loop {
                        f.name = translated!("用例 {n}", "Test case {n}");
                        if !names.contains(f.name.as_str()) {
                            break;
                        }
                        n += 1;
                    }
                } else {
                    f.name = if kind == SaveCase {
                        translated!("{} · 用例", "{} · Test case", d.name)
                    } else if self.ws.item_path(&d.id).is_none() && d.name == "新请求" {
                        tr("新请求").into()
                    } else {
                        d.name.clone()
                    };
                    f.info = tr("目录可用 / 分层。常见凭据保存成变量，文件路径不会保存。").into();
                }
            }
            Settings => {
                let m = &self.ws.manifest;
                f.name = m.name.clone();
                f.text = pretty(&json!({"variables":m.variables}));
                f.vars = Some(variables::Scoped::new("", &m.variables, &self.ctx.local));
            }
            Metadata => {
                f.text = pretty(
                    &json!({"owner":d.owner,"status":d.status,"tags":d.tags,"description":d.description,"responses":d.responses,"requestSchema":d.request_schema,"examples":d.examples}),
                );
                f.info = tr("接口描述、负责人、状态、标签和响应示例。应用后请保存。").into()
            }
            Ai => f.ai_open(&self.ws, &self.dir, &self.ctx.environment),
            Import => {
                f.info = imports::Options::hint();
            }
            NewProject => {
                f.info = tr("选择存放 wingapi.yaml 的文件夹。已有项目请用「打开项目」。").into()
            }
            _ => {}
        }
        if matches!(kind, Metadata | Settings) {
            f.fields = forms::Fields::load(kind, &f.text).ok();
        }
        self.dialog = f;
        ui.open_dialog("desk");
    }
    pub(super) fn collection(&mut self, ui: &mut Ui<'_>, key: &str) {
        self.popup(ui, EditCollection);
        if let Some(c) = self.ws.manifest.collection(key) {
            let f = &mut self.dialog;
            f.col = c.id.clone();
            f.name = c.name.clone();
            f.folder = c.base_url.clone();
            f.vars = Some(variables::Scoped::new(
                &collection_key(&c.id),
                &c.variables,
                &self.ctx.local,
            ));
            f.text = pretty(&json!({
                "variables": c.variables, "auth": c.auth, "folders": c.folders, "hooks": c.hooks
            }));
            f.fields = forms::Fields::load(f.kind, &f.text).ok();
        }
    }
    pub(super) fn folder(&mut self, ui: &mut Ui<'_>, key: &str, path: &str) {
        self.popup(ui, EditFolder);
        if let Some(c) = self.ws.manifest.collection(key) {
            let f = &mut self.dialog;
            f.col = c.id.clone();
            f.folder = path.into();
            f.info = format!("{} / {}", c.name, path.replace('/', " / "));
            let empty = Scope::default();
            let folder = c.folders.get(path).unwrap_or(&empty);
            f.text = pretty(folder);
            f.vars = Some(variables::Scoped::new(
                &folder_key(&c.id, path),
                &folder.variables,
                &self.ctx.local,
            ));
            f.fields = forms::Fields::load(f.kind, &f.text).ok();
        }
    }
    pub(super) fn switch(&mut self, root: &Path, new: Option<&str>) -> Result<()> {
        if self.cert_busy() {
            return Err(tr("请等待证书读写完成").into());
        }
        if self.vault.busy() {
            return Err(tr("请等待本机变量读写完成").into());
        }
        if self.git.writing() || self.git.conflict_edited() {
            return Err(tr("请先完成 Git 操作").into());
        }
        if self.importing.is_some() {
            return Err(tr("请等待导入完成").into());
        }
        self.flush_saves(None);
        if self.library.dirty() || self.pages.iter().any(|p| p.has_edits() || p.job.is_some()) {
            return Err(tr("请先保存或关闭草稿并结束发送").into());
        }
        let ws = if let Some(name) = new {
            Workspace::create(root, name)?
        } else {
            Workspace::open_indexed(root, &self.dir)?
        };
        self.persist();
        let updates = std::mem::take(&mut self.updates);
        *self = Self::load(ws, self.dir.clone());
        self.updates = updates;
        Ok(())
    }
    pub(super) fn files(&mut self, ui: &mut Ui<'_>) {
        if let Some([p]) = ui.file_dialog_result("project") {
            let r = self.switch(p, Option::None);
            self.report(r)
        }
        if let Some([p]) = ui.file_dialog_result("folder") {
            self.dialog.folder = p.display().to_string()
        }
        if self.dialog.kind == Import
            && let Some([p]) = ui.file_dialog_result("import")
        {
            self.dialog.import_file(p.clone(), ui.waker())
        }
        self.dialog.poll_preview();
        if let Some([p]) = ui.file_dialog_result("download") {
            let p = p.clone();
            let r = self.send(ui, Some(p));
            self.report(r)
        }
        if let Some(outcome) = ui.file_dialog_outcome("upload")
            && let Some((id, part)) = self.file_field.take()
            && let Some(p) = self.pages.iter_mut().find(|p| p.item.id == id)
        {
            let cpui::FileDialogOutcome::Chosen(paths) = outcome else {
                return;
            };
            let h = &mut p.item.request;
            if let Some(i) = part {
                let Some(f) = h.parts.get(i) else { return };
                if h.mode != "multipart" || f.kind != "file" || paths.is_empty() {
                    return;
                }
                // 同名文件按所选顺序生成多个独立的 multipart 字段。
                let template = f.clone();
                let files = paths.iter().enumerate().map(|(j, path)| {
                    let mut part = template.clone();
                    part.value = path.display().to_string();
                    part.enabled = true;
                    part.required &= j == 0;
                    p.chosen_files.insert(part.value.clone());
                    part
                });
                h.parts.splice(i..=i, files);
            } else if let [path] = paths
                && h.mode == "file"
            {
                h.body = path.display().to_string();
                p.chosen_files.insert(h.body.clone());
            } else {
                return;
            }
            p.error.clear();
            if p.schedule != Schedule::Manual {
                p.schedule = Schedule::Idle
            }
            p.dirty = true
        }
    }
    pub(super) fn dialogs(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open("desk") || ui.dialog_dismissed("desk") {
            self.pending = Option::None;
            self.dialog = Form::default();
            return;
        }
        let mut cancel = false;
        let mut apply = false;
        let mut deleted = false;
        let f = &mut self.dialog;
        let title = match f.kind {
            Popup::None => return,
            Import => tr("导入"),
            Collection => tr("新建 Collection"),
            Save => tr("保存请求"),
            Settings => tr("项目设置"),
            Ai => tr("AI 接入"),
            Confirm => tr("确认发送"),
            SaveCase => tr("另存为用例"),
            EditCollection => tr("集合设置"),
            EditFolder => tr("目录设置"),
            NewProject => tr("新建项目"),
            Metadata => tr("接口信息与示例"),
        };
        let mut hover = trace::Hover::new(
            &self.ws,
            &self.ctx,
            &self.vault,
            &mut self.completion,
            self.preferences.trace,
            &self.pages[self.active].item,
        );
        if matches!(f.kind, Collection | EditCollection) {
            hover.scope(&f.col, "");
        } else if f.kind == EditFolder {
            hover.scope(&f.col, &f.folder);
        }
        ui.dialog("desk").title(title).children(|ui| {
            let t = ui.theme();
            if f.parsing.is_some() {
                ui.text(tr("正在解析文件，项目尚未修改…")).muted();
                cancel = ui.button(tr("取消")).ghost().clicked();
                return;
            }
            if f.kind == EditFolder {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    variables::badge(ui, variables::Storage::Shared);
                    ui.text(&f.info)
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate()
                        .tooltip(&f.info);
                    if let Some(after) = f.fields.as_ref().and_then(forms::Fields::script_stage) {
                        let parent = f.folder.rsplit_once('/').map_or("", |(path, _)| path);
                        let scopes = steps::shared_scopes(&self.ws.manifest, &f.col, parent, after);
                        let n: usize = scopes.iter().map(|s| s.2).sum();
                        if n > 0 {
                            let sources = scopes
                                .iter()
                                .filter(|s| s.2 > 0)
                                .map(|(_, name, count)| format!("{name} ({count})"))
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.text(translated!("已继承 {n} 项", "Inherited · {n}"))
                                .text_sm()
                                .muted()
                                .tooltip(sources);
                        }
                    }
                });
            } else if f.kind != Confirm && !f.info.is_empty() {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if !matches!(f.kind, Import | Ai) {
                        variables::badge(ui, variables::Storage::Shared);
                    }
                    ui.text(&f.info).text_sm().muted().w_fill().truncate();
                });
            }
            if f.kind == Ai {
                cancel = f.ai_panel(ui, &self.ws, &self.dir, &self.pages[self.active].item);
                return;
            }
            if let Some((method, name)) = &f.case_parent {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(tr("所属接口")).text_sm().muted();
                    shell::method_label(ui, method);
                    ui.text(name).font_medium().w_fill().truncate();
                });
            }
            if matches!(
                f.kind,
                NewProject | Save | SaveCase | Collection | EditCollection | Settings
            ) {
                let label = if f.kind == SaveCase {
                    tr("用例名称")
                } else {
                    tr("名称")
                };
                let input = ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if f.info.is_empty() {
                        variables::badge(ui, variables::Storage::Shared);
                    }
                    ui.text_input(&mut f.name)
                        .placeholder(label)
                        .w_fill()
                        .aria_label(label)
                        .response()
                });
                if std::mem::take(&mut f.focus_name) {
                    ui.focus(&input);
                    ui.select_text(&input, 0..f.name.len());
                } else if f.kind == SaveCase && input.submitted() {
                    apply = true;
                }
            }
            let mut service_covered = false;
            match f.kind {
                SaveCase if f.case_parent.is_some() => {
                    if self.pages[self.active].item.kind == "Operation" {
                        ui.segmented(&mut f.bound)
                            .aria_label(tr("保存方式"))
                            .children(|s| {
                                s.item(false, tr("独立快照"));
                                s.item(true, tr("关联接口"));
                            });
                    }
                    ui.text(if f.bound {
                        tr("跟随已保存的接口，仅覆盖 Query 参数")
                    } else {
                        tr("保留当前请求，不随接口修改")
                    })
                    .text_sm()
                    .muted();
                }
                Save | SaveCase => {
                    let b = ui
                        .button(self.ws.manifest.collection(&f.col).map_or_else(
                            || {
                                if f.col == autosave::TEMP {
                                    tr(autosave::TEMP)
                                } else {
                                    tr("选择 Collection")
                                }
                            },
                            |c| c.name.as_str(),
                        ))
                        .icon(I::Cube)
                        .icon_end(I::ChevronDown)
                        .response();
                    ui.dropdown_menu(&b).children(|ui| {
                        if Self::temporary(&self.ws) == autosave::TEMP
                            && ui
                                .menu_item(tr(autosave::TEMP))
                                .checked(f.col == autosave::TEMP)
                                .clicked()
                        {
                            f.col = autosave::TEMP.into();
                        }
                        for c in &self.ws.manifest.services {
                            if ui.menu_item(&c.name).checked(f.col == c.id).clicked() {
                                f.col = c.id.clone()
                            }
                        }
                    });
                    ui.text_input(&mut f.folder)
                        .placeholder(tr("目录，如 会员/查询（可选）"))
                        .w_fill()
                        .aria_label(tr("目录"));
                }
                Collection | EditCollection => {
                    hover.input(
                        ui,
                        &mut f.folder,
                        trace::Input::Auth(false),
                        tr("服务地址"),
                        tr("服务地址，例如 https://api.example.com（可选）"),
                    );
                    if !f.folder.is_empty() && f.fields.is_some() && let Some(vars) = &f.vars {
                        service_covered = vars.service_override(ui, &hover);
                    }
                }
                Import if f.batch.is_none() => {
                    ui.checkbox(
                        &mut f.include_steps,
                        tr("包含环境和前后置操作（脚本原文随项目保存，默认停用）"),
                    );
                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui.button(tr("选择文件…")).icon(I::Folder).clicked() {
                            ui.show_file_dialog("import", FileDialog::open_file())
                        }
                        if ui.button(translated!("Postman 3.0 目录…","Postman 3.0 folder…")).clicked(){
                            ui.show_file_dialog("import", FileDialog::open_folder())
                        }
                        if ui.button(tr("从剪贴板粘贴")).ghost().clicked()
                            && let Some(s) = ui.clipboard_text()
                        {
                            if s.len() > 128 * 1024 && !curl::looks_like(&s) {
                                f.import_source(move || Ok(s), ui.waker());
                            } else {
                                f.text = s
                            }
                        }
                    });
                }
                Import => {
                    if let Some(batch) = f.batch.as_ref() {
                        f.imports.controls(ui, batch);
                    }
                }
                NewProject => {
                    if ui.button(tr("选择项目文件夹…")).clicked() {
                        ui.show_file_dialog("folder", FileDialog::open_folder())
                    }
                    ui.text(&f.folder).truncate().w_fill();
                }
                _ => {}
            }
            if matches!(
                f.kind,
                Settings
                    | EditCollection
                    | EditFolder
                    | Metadata
                    | Import
                    | Confirm
            ) {
                let height = match f.kind {
                    EditFolder => (ui.window_size().1 - 210.).clamp(130., 370.),
                    EditCollection => {
                        let extra = if service_covered { 36. } else { 0. };
                        (ui.window_size().1 - 294. - extra).clamp(130., 370.)
                    }
                    _ => (ui.window_size().1 - 294.).clamp(130., 340.),
                };
                if f.kind == Confirm || f.batch.is_some() {
                    ui.column()
                        .h(if f.kind == Confirm { 116. } else { height })
                        .w_fill()
                        .children(|ui| {
                            panels::code(
                                ui,
                                if f.kind == Confirm { &f.info } else { &f.text },
                                486.,
                                false,
                            )
                        });
                } else if let Some(fields) = &mut f.fields {
                    fields.paint(ui, f.kind, height, &mut hover, f.vars.as_mut());
                } else if let Some(vars) = &mut f.vars && !vars.table.edit_git {
                    if ui.button(tr("编辑 Git 值")).small().icon(I::GitBranch).clicked() {
                        vars.table.edit_git = true;
                    }
                    ui.textarea(&mut f.text).read_only().mono().w_fill().h(height - 34.).aria_label(tr("内容"));
                } else if f.vars.is_some() {
                    hover.input(
                        ui,
                        &mut f.text,
                        trace::Input::Body(cpui::Sizing::Fixed(height)),
                        tr("内容"),
                        "",
                    );
                } else {
                    ui.textarea(&mut f.text)
                        .mono()
                        .w_fill()
                        .h(height)
                        .aria_label(tr("内容"));
                }
            }
            hover.show(ui, false);
            if !f.error.is_empty() {
                ui.text(notice(&f.error))
                    .text_color(t.danger)
                    .truncate()
                    .w_fill();
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                if matches!(
                    f.kind,
                    Settings | EditCollection | EditFolder | Metadata
                ) && ui
                    .button(if f.fields.is_some() {
                        tr("高级 JSON")
                    } else {
                        tr("表单")
                    })
                    .small()
                    .ghost()
                    .clicked()
                {
                    f.error.clear();
                    if let Some(fields) = &f.fields {
                        match fields.json(f.vars.as_ref()) {
                            Ok(text) => {
                                f.text = text;
                                f.fields = None;
                            }
                            Err(e) => f.error = e,
                        }
                    } else {
                        match f.read_fields() {
                            Ok(fields) => f.fields = Some(fields),
                            Err(e) => f.error = e,
                        }
                    }
                }
                if f.kind == EditCollection && ui.button(tr("删除空集合")).small().ghost().clicked()
                {
                    deleted = true;
                    apply = true
                }
                ui.spacer();
                cancel = ui.button(tr("取消")).ghost().clicked();
                {
                    let label = match f.kind {
                        Import if f.batch.is_some() => tr("确认导入"),
                        Import if curl::looks_like(&f.text) => tr("打开为草稿"),
                        Import => tr("预览导入"),
                        Confirm => tr("确认发送"),
                        Save | SaveCase => tr("确认保存"),
                        NewProject | Collection => tr("创建"),
                        _ => tr("应用"),
                    };
                    if ui.button(label).primary().clicked() {
                        apply = true
                    }
                }
            });
        });
        if apply {
            let mut form = std::mem::take(&mut self.dialog);
            match self.apply(ui, &mut form, deleted) {
                Ok(true) => cancel = true,
                Ok(false) => self.dialog = form,
                Err(e) => {
                    form.error = e;
                    self.dialog = form;
                }
            }
        }
        if cancel {
            ui.close_dialog("desk");
            self.dialog = Form::default();
            self.pending = Option::None
        }
    }
    fn apply(&mut self, ui: &mut Ui<'_>, f: &mut Form, delete: bool) -> Result<bool> {
        if !delete {
            if let Some(fields) = &f.fields {
                f.text = fields.json(f.vars.as_ref())?;
            } else if f.vars.is_some() {
                f.read_fields()?;
            }
        }
        let mut pending = None;
        let mut share = false;
        if !delete && let Some(vars) = &f.vars {
            pending = vars.pending(&self.ctx)?;
            if pending.is_some() && (self.vault.loading || self.vault.unavailable) {
                return Err(tr("请先完成本机变量加载").into());
            }
            // 表格的 Git 列和高级 JSON 均须先解锁才能修改，重新锁定不应丢弃已编辑的值。
            share = vars.table.git_authorized();
        }
        if matches!(
            f.kind,
            NewProject
                | Collection
                | EditCollection
                | EditFolder
                | Save
                | SaveCase
                | Settings
                | Import
        ) {
            self.writable()?;
        }
        f.error.clear();
        let name = f.name.trim();
        if !delete
            && matches!(
                f.kind,
                NewProject | Save | SaveCase | Collection | EditCollection | Settings
            )
            && name.is_empty()
        {
            return Err(tr("请填写名称").into());
        }
        match f.kind {
            Confirm => {
                let (plan, out, key) = self.pending.take().ok_or(tr("请重新发送"))?;
                if key != self.current().item.id {
                    return Err(tr("标签已改变，请重新发送").into());
                }
                self.start_request(plan, ui.waker(), out)?
            }
            Import => {
                if f.batch
                    .as_ref()
                    .is_some_and(|b| b.supports_variable_storage() && b.variable_count() > 0)
                    && f.imports.storage != wingapi_app::storage::Storage::Shared
                    && (self.vault.busy() || self.vault.unavailable)
                {
                    return Err(tr("请等待本机变量读写完成").into());
                }
                if let Some(mut b) = f.batch.take() {
                    let local = f.imports.prepare(&mut b);
                    self.start_import(b, local, f.imports.storage, ui.waker())?;
                } else if curl::looks_like(&f.text) {
                    self.paste_curl(&f.text)?
                } else if f.text.len() > 128 * 1024 {
                    let text = std::mem::take(&mut f.text);
                    f.import_source(move || Ok(text), ui.waker());
                    return Ok(false);
                } else {
                    let (summary, b) =
                        imports::preview(&f.text, f.include_steps)?;
                    f.text = summary;
                    f.info = tr("请核对接口、用例与未导入字段。确认前不会写入项目。").into();
                    f.batch = Some(b);
                    return Ok(false);
                }
            }
            NewProject => {
                if f.folder.is_empty() {
                    return Err(tr("请选择文件夹").into());
                }
                self.switch(Path::new(&f.folder), Some(name))?
            }
            Save | SaveCase => self.save(f)?,
            EditFolder => {
                let scope: Scope = decode(&f.text)?;
                let mut m = self.ws.manifest.clone();
                let c = m
                    .services
                    .iter_mut()
                    .find(|c| c.id == f.col)
                    .ok_or(tr("找不到 Collection"))?;
                // 仅由请求路径生成的目录，未修改时不写入空配置。
                if c.folders.get(&f.folder).unwrap_or(&Scope::default()) != &scope {
                    c.folders.insert(f.folder.clone(), scope);
                    self.ws.update_variables(m, share)?;
                }
                self.message = tr("目录已更新").into()
            }
            Collection | EditCollection => {
                let mut m = self.ws.manifest.clone();
                if delete {
                    m.services.retain(|c| c.id != f.col)
                } else if f.kind == Collection {
                    let mut c = wingapi_app::api::Collection::new(name);
                    c.base_url = f.folder.trim().into();
                    f.col = c.id.clone();
                    m.services.push(c)
                } else {
                    #[derive(Deserialize)]
                    struct Config {
                        auth: Auth,
                        variables: Vars,
                        folders: std::collections::BTreeMap<String, Scope>,
                        hooks: Option<Hooks>,
                    }
                    let cfg: Config = decode(&f.text)?;
                    let c = m
                        .services
                        .iter_mut()
                        .find(|c| c.id == f.col)
                        .ok_or(tr("找不到 Collection"))?;
                    if c.name != f.name {
                        c.name = name.into();
                    }
                    if c.base_url != f.folder {
                        c.base_url = f.folder.trim().into();
                    }
                    c.auth = cfg.auth;
                    c.variables = cfg.variables;
                    c.folders = cfg.folders;
                    if let Some(hooks) = cfg.hooks {
                        c.hooks = hooks;
                    }
                }
                if m != self.ws.manifest {
                    self.ws.update_variables(m, share)?;
                }
                if f.kind == Collection
                    && !self.ws.items.iter().any(|i| i.id == self.current().item.id)
                {
                    self.page().item.service = f.col.clone()
                }
                self.view = 0;
                self.message = tr("Collection 已更新").into()
            }
            Settings => {
                #[derive(Deserialize)]
                struct Config {
                    variables: Vars,
                }
                let cfg: Config = decode(&f.text)?;
                let mut m = self.ws.manifest.clone();
                if m.name != f.name {
                    m.name = name.into();
                }
                m.variables = cfg.variables;
                if m != self.ws.manifest {
                    self.ws.update_variables(m, share)?;
                }
            }
            Metadata => {
                #[derive(Deserialize)]
                struct Meta {
                    description: String,
                    owner: String,
                    status: String,
                    tags: Vec<String>,
                    responses: Vec<Value>,
                    #[serde(rename = "requestSchema")]
                    schema: Value,
                    examples: Vec<Value>,
                }
                let m: Meta = decode(&f.text)?;
                let p = self.page();
                p.dirty = true;
                let d = &mut p.item;
                d.description = m.description;
                d.owner = m.owner;
                d.status = m.status;
                d.tags = m.tags;
                d.responses = m.responses;
                d.request_schema = m.schema;
                d.examples = m.examples;
            }
            _ => {}
        }
        if let Some(local) = pending {
            self.ctx.local = local;
            self.vault.save(&self.ctx.local);
        }
        Ok(true)
    }
    pub(super) fn prepare_case(&self, d: &mut Item) -> Result<()> {
        if d.kind == "Case" && !d.snapshot {
            let parent = self.ws.read_item(&d.operation_ref)?;
            let mut check = d.request.clone();
            check.query = parent.request.query.clone();
            if check != parent.request {
                return Err(tr("绑定用例只能覆盖 Query，其他修改请另存为快照").into());
            }
            d.query = d.request.query.clone();
            d.request = Http::default();
        }
        Ok(())
    }
    pub(super) fn save(&mut self, f: &Form) -> Result<()> {
        let mut d = self.current().edits()?;
        let another = f.kind == SaveCase;
        if another {
            d = d.as_case(!f.bound)
        } else {
            self.prepare_case(&mut d)?;
        }
        d.name = f.name.trim().into();
        d.folder = f.folder.trim_matches('/').into();
        d.service = f.col.clone();
        if let Some(c) = self.destination(&mut d) {
            let mut m = self.ws.manifest.clone();
            m.services.push(c);
            self.ws.update(m)?;
        }
        self.ws.save(&d)?;
        let d = self.ws.resolve(&d)?;
        self.collapsed.remove(&d.service);
        if another {
            self.open(d, false);
            self.locate();
        } else {
            let p = self.page();
            p.item = d;
            p.dirty = false;
            p.schedule = Schedule::Idle;
            p.capture_draft = false;
        }
        self.view = 0;
        self.saved_dirty = true;
        self.message = tr("已保存到本地 · 常见凭据仅在当前草稿保留").into();
        Ok(())
    }
}
