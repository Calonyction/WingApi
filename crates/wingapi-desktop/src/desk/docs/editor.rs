//! 接口文档独立保存，切换到调试时不改变请求及响应。
use super::*;
#[path = "studio.rs"]
pub(super) mod studio;
use api_docs::{Block, DocField};
use std::time::Instant;

pub(in crate::desk) const TAB: usize = 11;

pub(in crate::desk) struct Editor {
    original: Option<String>,
    source: String,
    pub(in crate::desk) dirty: bool,
    view: usize,
    preview: Result<Vec<Block>>,
    models: std::collections::BTreeMap<String, serde_json::Value>,
    status: String,
    check: Instant,
    confirm: bool,
    assist: bool,
    model: String,
    instruction: String,
    task: Option<(String, Receiver<Result<String>>)>,
    suggestion: Option<(String, Vec<wingapi_git::Row>)>,
}

impl Editor {
    fn load(ws: &Workspace, item: &Item) -> Result<Self> {

        let original = document_source::read_doc(&ws.root, &item.id)?;
        let source = original
            .clone()
            .unwrap_or_else(|| api_docs::generate(item, english()));
        Self::from_text(ws, item, original, source)
    }

    fn from_text(ws: &Workspace, item: &Item, original: Option<String>, source: String) -> Result<Self> {
        let models = ws.doc_models(item)?;
        Ok(Self {
            original,
            preview: api_docs::parse(&source, item, &models),
            models,
            source,
            dirty: false,
            view: 1,
            status: String::new(),
            check: Instant::now(),
            confirm: false,
            assist: false,
            model: String::new(),
            instruction: translated!(
                "补充字段说明，标记需要确认的业务规则",
                "Explain fields and flag unconfirmed rules"
            ),
            task: None,
            suggestion: None,
        })
    }

    fn update(&mut self, item: &Item) {
        self.dirty = self.original.as_ref() != Some(&self.source);
        self.preview = api_docs::parse(&self.source, item, &self.models);
        self.status.clear();
        self.confirm = false;
    }

    fn save(&mut self, ws: &Workspace, item: &Item) -> Result<()> {
        self.preview = api_docs::parse(&self.source, item, &self.models);
        if let Err(e) = &self.preview {
            return Err(e.clone());
        }
        ws.save_doc(&item.id, self.original.as_deref(), &self.source)?;
        self.original = Some(self.source.clone());
        self.dirty = false;
        self.confirm = false;
        self.status = tr("文档已保存").into();
        Ok(())
    }

    fn propose(&mut self, text: String) {
        if text == self.source {
            self.status = translated!("内容没有变化", "No changes");
            return;
        }
        let diff = wingapi_git::align(&self.source, &text);
        self.suggestion = Some((text, diff));
        self.status.clear();
    }

    fn review(&mut self, ui: &mut Ui<'_>, item: &Item) {
        let Some((replacement, diff)) = &self.suggestion else {
            return;
        };
        let t = ui.theme();
        let mut accept = false;
        let mut discard = false;
        ui.row()
            .w_fill()
            .h(40)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.heading(tr("查看差异"));
                ui.spacer();
                discard = ui.button(tr("取消")).ghost().small().clicked();
                accept = ui.button(tr("应用到编辑器")).primary().small().clicked();
            });
        let left: Vec<_> = self.source.lines().collect();
        let right: Vec<_> = replacement.lines().collect();
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                for row in diff {
                    let mut show = |prefix: &str, s: &str, color: cpui::Color| {
                        ui.row()
                            .w_fill()
                            .px(8)
                            .py(3)
                            .gap(8)
                            .bg(t.surface.mix(color, if row.changed { 0.1 } else { 0. }))
                            .children(|ui| {
                                ui.text(prefix).mono().text_color(color);
                                ui.text(s).mono().text_sm().w_fill().selectable();
                            });
                    };
                    if row.changed {
                        if let Some(i) = row.a {
                            show("−", left[i], t.danger)
                        }
                        if let Some(i) = row.b {
                            show("+", right[i], t.success)
                        }
                    } else if let Some(i) = row.a {
                        show(" ", left[i], t.muted_foreground)
                    }
                }
            });
        });
        if accept {
            self.source = self.suggestion.take().unwrap().0;
            self.update(item);
            self.assist = false;
        } else if discard {
            self.suggestion = None;
        }
    }

    fn assistant(&mut self, ui: &mut Ui<'_>, item: &Item, target: Option<bool>, original: Option<&str>) {
        if let Some((base, rx)) = &self.task {
            match rx.try_recv() {
                Ok(Ok(text)) if base == &self.source => self.propose(text),
                Ok(Ok(_)) => {
                    self.status = translated!(
                        "文档已变化，请重新生成建议",
                        "The document changed. Generate again."
                    )
                }
                Ok(Err(e)) => self.status = notice(&e).into_owned(),
                Err(TryRecvError::Disconnected) => self.status = tr("文档生成中断").into(),
                Err(TryRecvError::Empty) => {
                    ui.row()
                        .w_fill()
                        .h(36)
                        .items_center()
                        .gap(8)
                        .children(|ui| {
                            ui.text(translated!("正在等待本机模型…", "Waiting for local model…"))
                                .muted();
                            if ui.button(tr("取消")).small().clicked() {
                                self.task = None;
                            }
                        });
                    return;
                }
            }
            self.task = None;
        }
        if !self.assist {
            return;
        }
        ui.column().w_fill().gap(6).py(6).children(|ui|{
            ui.text(translated!("生成时会将当前文档（含对照原文）、修改要求和接口结构发送给本机 Ollama。","Generate sends the document (including the original), your instructions and the API structure to local Ollama.")).text_sm().muted().w_fill();
            ui.row().w_fill().items_center().gap(6).children(|ui|{
                let width=(ui.available_width()*0.25).clamp(85.,180.);
                ui.text_input(&mut self.model).w(width).small().placeholder("Ollama").aria_label(tr("模型名称"));
                ui.text_input(&mut self.instruction).w_fill().small().aria_label(tr("修改要求")).placeholder(tr("修改要求"));
                if ui.button(tr("生成建议")).small().disabled(self.model.trim().is_empty()).clicked(){
                    let (model,instruction,source)=(self.model.clone(),self.instruction.clone(),self.source.clone());
                    let english=target.unwrap_or_else(english);
                    let original=original.map(str::to_owned);
                    let item=item.clone();
                    let models=self.models.clone();
                    let wake=ui.waker();
                    let (tx,rx)=mpsc::channel();
                    self.task=Some((source.clone(),rx));
                    self.status.clear();
                    std::thread::spawn(move||{
                        let _=tx.send(wingapi_app::docs::suggest(&model,&instruction,&source,&item,&models,english,original.as_deref()));
                        wake.wake();
                    });
                }
            });
        });
    }

    fn copy_prompt(&mut self, ui: &mut Ui<'_>, ws: &Workspace, item: &Item) {
        let id = &item.id;
        let path = ai::cli()
            .ok()
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("wingapi"));
        let cli = format!("{} docs", wingapi_app::automation::command(&path, &ws.root));
        ui.copy_text(translated!(
            "优化接口 {id} 的文档，保留已有说明，用 JSONC 注释说明字段，未知规则标记待确认，不写入真实凭据。只改文档。按以下命令读取已保存文档和结构，使用 get 返回的 version 替换 VERSION。将候选 Markdown 通过标准输入交给 preview 和 set，展示差异，等我确认后再去掉 --dry-run。\n{cli} get {id}\n{cli} generate {id}\n{cli} preview {id} -\n{cli} set {id} - --if-match VERSION --dry-run",
            "Improve docs for {id}. Preserve existing notes, add JSONC field comments, flag unknown rules and omit credentials. Only edit documentation. Read the saved document and structure below. Replace VERSION with the version returned by get. Pipe the proposed Markdown to preview and set. Show the diff and wait for confirmation before removing --dry-run.\n{cli} get {id}\n{cli} generate {id} --lang en\n{cli} preview {id} -\n{cli} set {id} - --if-match VERSION --dry-run"
        ));
        self.status = tr("已复制 AI 指令").into();
    }

    fn render(&mut self, ui: &mut Ui<'_>, ws: &Workspace, item: &Item) -> bool {
        let room = ui.available_width();
        let compact = room < 570.;
        let t = ui.theme();
        let mut save = false;
        let mut reload = false;
        let mut generate = false;
        if self.suggestion.is_some() {
            self.review(ui, item);
            return false;
        }
        ui.request_repaint_after(Duration::from_secs(1));
        if self.check.elapsed() >= Duration::from_secs(1) {
            self.check = Instant::now();
            match document_source::read_doc(&ws.root, &item.id) {
                Ok(text) if text != self.original && self.dirty => {
                    self.status = tr("文档已被修改，请重新读取后合并").into()
                }
                Ok(text) if text != self.original => reload = true,
                Err(e) => self.status = notice(&e).into_owned(),
                _ => {}
            }
        }
        ui.row()
            .w_fill()
            .h(36)
            .gap(5)
            .items_center()
            .children(|ui| {
                let views = [tr("源码"), tr("分栏"), tr("预览")];
                for (i, title) in views.iter().enumerate() {
                    let b = ui.button(*title).small();
                    if (if self.view == i { b } else { b.ghost() }).clicked() {
                        self.view = i;
                    }
                }
                ui.spacer();
                if !compact
                    && ui
                        .button(tr("重新生成"))
                        .small()
                        .ghost()
                        .icon(I::Refresh)
                        .clicked()
                {
                    generate = true;
                }
                if ui.button("AI").small().ghost().icon(I::Sparkle).clicked() {
                    self.assist = !self.assist;
                }
                let more = ui
                    .button(tr("更多"))
                    .small()
                    .ghost()
                    .icon(I::More)
                    .icon_only()
                    .tooltip(tr("更多"))
                    .response();
                ui.dropdown_menu(&more).children(|ui| {
                    if compact && ui.menu_item(tr("重新生成")).clicked() {
                        generate = true;
                    }
                    if ui.menu_item(tr("复制 AI 指令")).clicked() {
                        self.copy_prompt(ui, ws, item);
                    }
                    if ui.menu_item(tr("复制源码")).clicked() {
                        ui.copy_text(&self.source)
                    }
                    if ui.menu_item(tr("从磁盘重新加载")).clicked() {
                        reload = true;
                    }
                    for tag in ["<Params />", "<RequestBody />", "<Responses />"] {
                        if ui.menu_item(tag).clicked() {
                            self.source.push_str(&format!("\n{tag}\n"));
                            self.update(item);
                        }
                    }
                });
                if ui.button(tr("保存文档")).small().primary().clicked() {
                    save = true;
                }
            });
        if generate {
            self.propose(api_docs::generate(item, english()));
        } else if reload && self.dirty && !self.confirm {
            self.confirm = true;
            self.status = tr("再次点击以替换编辑区内容").into();
        } else if reload {
            match Self::load(ws, item) {
                Ok(mut next) => {
                    next.view = self.view;
                    *self = next
                }
                Err(e) => self.status = notice(&e).into_owned(),
            }
        }
        self.assistant(ui, item, None, None);
        if self.assist
            && self.task.is_none()
            && ui.button(tr("复制 AI 指令")).small().ghost().clicked()
        {
            self.copy_prompt(ui, ws, item);
        }
        if self.suggestion.is_some() {
            ui.request_repaint();
            return false;
        }
        line(ui);
        let edit = |ui: &mut Ui<'_>, this: &mut Self| {
            ui.column().fill().gap(7).pt(8).children(|ui| {
                ui.row()
                    .w_fill()
                    .h(22)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        ui.icon(I::FileText).size(14).text_color(t.muted_foreground);
                        ui.text(format!("docs/api/{}.md", item.id))
                            .mono()
                            .text_sm()
                            .muted()
                            .w_fill()
                            .truncate();
                        if this.dirty {
                            ui.text(tr("未保存")).text_sm().text_color(t.warning);
                        } else if this.original.is_none() {
                            ui.text(tr("自动生成")).text_sm().muted();
                        }
                    });
                if ui
                    .textarea(&mut this.source)
                    .mono()
                    .no_wrap()
                    .w_fill()
                    .h_fill()
                    .aria_label(tr("文档源码"))
                    .changed()
                {
                    this.update(item);
                }
            });
        };
        let preview = |ui: &mut Ui<'_>, this: &Self| {
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(14).gap(10).children(|ui| {
                    ui.heading(&item.name).text_size(19).w_fill();
                    ui.text(format!(
                        "{}  {}",
                        item.request.method,
                        site::public_path(&item.request)
                    ))
                    .mono()
                    .w_fill()
                    .text_color(blue(t))
                    .selectable();
                    line(ui);
                    match &this.preview {
                        Ok(blocks) => {
                            for b in blocks {
                                render_block(ui, b);
                            }
                        }
                        Err(e) => {
                            ui.text(notice(e)).w_fill().text_color(t.danger);
                        }
                    }
                });
            });
        };
        match self.view {
            0 => edit(ui, self),
            2 => preview(ui, self),
            _ if compact => {
                ui.column().fill().gap(6).children(|ui| {
                    edit(ui, self);
                    preview(ui, self);
                });
            }
            _ => {
                ui.row().fill().gap(10).children(|ui| {
                    edit(ui, self);
                    preview(ui, self);
                });
            }
        }
        ui.row()
            .w_fill()
            .h(27)
            .gap(6)
            .items_center()
            .children(|ui| {
                if !self.status.is_empty() {
                    ui.text(&self.status)
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .tooltip(&self.status);
                } else if let Err(e) = &self.preview {
                    ui.text(notice(e))
                        .text_sm()
                        .w_fill()
                        .truncate()
                        .text_color(t.danger);
                } else {
                    ui.text(translated!(
                        "Markdown · 在 JSONC 字段上方写 // 说明 @required 或 @optional",
                        "Markdown · Add // notes @required or @optional above JSONC fields"
                    ))
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate();
                }
            });
        save
    }
}

fn field_row(ui: &mut Ui<'_>, field: Option<&DocField>) {
    let t = ui.theme();
    let titles = [tr("名称"), tr("类型"), tr("必填"), tr("描述")];
    let values = field.map(|f| {
        [
            f.name.as_str(),
            f.ty.as_str(),
            match f.required {
                Some(true) => tr("是"),
                Some(false) => tr("否"),
                None => "—",
            },
            f.description.as_str(),
        ]
    });
    let labels = values.unwrap_or(titles);
    let w = ui.available_width();
    ui.row()
        .w_fill()
        .gap(6)
        .py(5)
        .px(6)
        .bg(if field.is_none() { t.muted } else { t.surface })
        .children(|ui| {
            for (i, text) in labels.iter().enumerate() {
                let cell = ui.text(*text).text_sm().selectable();
                match i {
                    0 => {
                        cell.w(w * 0.27).font_semibold();
                    }
                    1 => {
                        cell.w(w * 0.18).muted();
                    }
                    2 => {
                        cell.w(if english() { 59 } else { 34 }).muted();
                    }
                    _ => {
                        cell.w_fill();
                    }
                }
            }
        });
}

fn render_block(ui: &mut Ui<'_>, block: &Block) {
    let t = ui.theme();
    match block {
        Block::Heading(s) => {
            ui.text(s)
                .font_semibold()
                .text_size(16)
                .w_fill()
                .selectable();
        }
        Block::Text(s) => {
            ui.text(s).w_fill().selectable();
        }
        Block::Quote(s) | Block::Code(s) => {
            ui.column()
                .w_fill()
                .bg(t.muted)
                .p(10)
                .rounded(7)
                .children(|ui| {
                    let text = ui.text(s).selectable().w_fill();
                    if matches!(block, Block::Code(_)) {
                        text.mono().text_sm();
                    } else {
                        text.text_color(blue(t));
                    }
                });
        }
        Block::Fields(rows) if !rows.is_empty() => {
            ui.column().w_fill().children(|ui| {
                field_row(ui, None);
                for f in rows {
                    field_row(ui, Some(f));
                    line(ui);
                }
            });
        }
        Block::Table(rows) => {
            ui.column().w_fill().children(|ui| {
                for (i, row) in rows.iter().enumerate() {
                    ui.row().w_fill().py(5).gap(6).children(|ui| {
                        for cell in row {
                            let label = ui.text(cell).text_sm().w_fill().selectable();
                            if i == 0 {
                                label.font_semibold();
                            }
                        }
                    });
                    line(ui);
                }
            });
        }
        _ => {}
    }
}

impl Page {
    pub(in crate::desk) fn detach_doc(&mut self) {
        if let Some(editor) = &mut self.doc
            && editor.dirty
        {
            editor.original = None;
            editor.task = None;
            editor.suggestion = None;
        } else {
            self.doc = None;
        }
    }
    pub(in crate::desk) fn doc_dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(|e| e.dirty)
    }
}

impl Desk {
    pub(in crate::desk) fn save_doc(&mut self) {
        let result = self.writable().and_then(|_| {
            let p = &mut self.pages[self.active];
            p.doc
                .as_mut()
                .ok_or(tr("请先保存接口"))?
                .save(&self.ws, &p.item)
        });
        if result.is_ok() {
            self.git.changed();
        }
        if let Err(e) = result {
            self.message = notice(&e).into_owned();
            if let Some(doc) = self.pages[self.active].doc.as_mut() {
                doc.status = self.message.clone();
            }
        }
    }

    pub(in crate::desk) fn doc_editor(&mut self, ui: &mut Ui<'_>) {
        let p = &mut self.pages[self.active];
        if self.ws.item_path(&p.item.id).is_none() || p.item.kind != "Operation" || p.item.deleted {
            if let Some(editor) = &mut p.doc
                && editor.dirty
            {
                ui.column().fill().gap(8).children(|ui| {
                    ui.text(tr("请先保存接口"));
                    if ui.button(tr("复制源码")).clicked() {
                        ui.copy_text(editor.source.clone());
                    }
                    ui.textarea(&mut editor.source)
                        .mono()
                        .no_wrap()
                        .w_fill()
                        .h_fill();
                });
                return;
            }
            let is_case = p.item.kind == "Case";
            ui.column().fill().center().gap(10).children(|ui| {
                if is_case {
                    ui.text(tr("请在所属接口中编辑文档")).muted();
                } else if ui.button(tr("请先保存接口")).clicked() {
                    self.popup(ui, Popup::Save);
                }
            });
            return;
        }
        if p.doc.is_none() {
            match Editor::load(&self.ws, &p.item) {
                Ok(editor) => p.doc = Some(Box::new(editor)),
                Err(e) => {
                    ui.text(notice(&e)).muted();
                    return;
                }
            }
        }
        if let Some(editor) = p.doc.as_mut()
            && editor.render(ui, &self.ws, &p.item)
        {
            self.save_doc();
        }
    }
}
