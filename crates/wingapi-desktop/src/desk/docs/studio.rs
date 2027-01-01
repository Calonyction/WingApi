//! 文档工作区共用接口的 Markdown 编辑器。站点只保存公开顺序和引用。
use super::*;
use wingapi_app::docs::book::{self, Entry, Outline, Page as Document};

fn l(zh: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { zh }
}

// 查询、折叠或项目版本变化时才更新行索引。绘制时只读取可见行。
#[derive(Default)]
struct Rows {
    version: Option<u64>,
    reveal: bool,
    picking: bool,
    search: String,
    outline: Vec<(usize, Option<usize>, bool)>,
    groups: Vec<Vec<usize>>,
    choices: Vec<(usize, Option<usize>)>,
    counts: Vec<usize>,
}

impl Rows {
    fn update(
        &mut self,
        ws: &Workspace,
        tree: &Outline,
        search: &str,
        folded: &BTreeSet<String>,
        pick: Option<&BTreeSet<String>>,
    ) {
        use std::collections::HashMap;
        if self.version == Some(ws.catalog_version())
            && self.picking == pick.is_some()
            && self.search == search
        {
            return;
        }
        self.version = Some(ws.catalog_version());
        self.picking = pick.is_some();
        self.search = search.to_owned();
        let q = search.trim().to_lowercase();
        self.outline.clear();
        self.choices.clear();
        self.groups.clear();
        if let Some(selected) = pick {
            let groups: HashMap<_, _> = ws
                .manifest
                .services
                .iter()
                .enumerate()
                .map(|(i, c)| (c.id.as_str(), i))
                .collect();
            self.groups.resize_with(groups.len(), Vec::new);
            self.counts = vec![0; groups.len()];
            for (idx, item) in ws.items.iter().enumerate() {
                if item.kind != "Operation" || item.deleted {
                    continue;
                }
                let Some(&g) = groups.get(item.service.as_str()) else {
                    continue;
                };
                if !q.is_empty()
                    && ![
                        &ws.manifest.services[g].name,
                        &item.name,
                        &item.request.method,
                        &item.request.path,
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&q))
                {
                    continue;
                }
                self.groups[g].push(idx);
                self.counts[g] += usize::from(selected.contains(&item.id));
            }
            for (g, items) in self.groups.iter().enumerate() {
                if items.is_empty() {
                    continue;
                }
                self.choices.push((g, None));
                if !q.is_empty() || !folded.contains(&ws.manifest.services[g].id) {
                    self.choices.extend(items.iter().map(|&idx| (g, Some(idx))));
                }
            }
        } else {
            let mut grouped = false;
            let mut hidden = false;
            let mut positions: HashMap<&str, usize> = tree
                .entries
                .iter()
                .filter(|e| e.kind == "api")
                .map(|e| (e.id.as_str(), usize::MAX))
                .collect();
            if !positions.is_empty() {
                for (i, d) in ws.items.iter().enumerate() {
                    if let Some(v) = positions.get_mut(d.id.as_str()) {
                        *v = i
                    }
                }
            }
            for (i, e) in tree.entries.iter().enumerate() {
                if e.kind == "chapter" {
                    grouped = true;
                    hidden = q.is_empty() && folded.contains(&e.id)
                } else if hidden {
                    continue;
                }
                let item = positions
                    .get(e.id.as_str())
                    .copied()
                    .filter(|idx| *idx != usize::MAX);
                if !q.is_empty()
                    && !e.title.to_lowercase().contains(&q)
                    && !e.en.to_lowercase().contains(&q)
                    && !item.is_some_and(|j| {
                        ws.items[j].request.path.to_lowercase().contains(&q)
                            || ws.items[j].request.method.to_lowercase().contains(&q)
                    })
                {
                    continue;
                }
                self.outline.push((i, item, grouped));
            }
        }
    }
}

#[derive(Default)]
pub(in crate::desk) struct Library {
    pub(in crate::desk) open: bool,
    pub(in crate::desk) refresh: bool,
    tree: Option<Outline>,
    last_site: Option<String>,
    sites: Vec<(String, String)>,
    active: String,
    tabs: Vec<String>,
    pins: BTreeSet<String>,
    en: bool,
    view: usize,
    page: Option<(Document, Box<Editor>)>,
    search: String,
    folded: BTreeSet<String>,
    pick: Option<BTreeSet<String>>,
    form: Option<Entry>,
    message: String,
    rows: Rows,
    pub(in crate::desk) auto_save: bool,
    schedule: Schedule,
    preview_due: Option<Instant>,
    preview_job: Option<Receiver<(String, Result<Vec<Block>>)>>,
}

enum Action {
    Open(String),
    Close(usize),
    Back,
    Site(String),
    View(usize, bool),
    Apply(Outline, String),
    Save,
    Reload,
    Publish,
}

fn toggle(set: &mut BTreeSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.into());
    }
}

impl Library {
    pub(in crate::desk) fn dirty(&self) -> bool {
        self.page.as_ref().is_some_and(|(_, e)| e.dirty)
    }

    fn load(&mut self, ws: &Workspace, site: &str) -> Result<()> {
        let tree = Outline::load(ws, site)?;
        self.sites = book::sites(ws)?
            .into_iter()
            .map(|id| {
                let title = if id == tree.id {
                    tree.title.clone()
                } else {
                    Outline::load(ws, &id)
                        .map(|o| o.title)
                        .unwrap_or_else(|_| id.clone())
                };
                (id, title)
            })
            .collect();
        if self.tree.as_ref().is_none_or(|t| t.id != site) {
            self.folded.clear();
            self.tabs.clear();
            self.active.clear();
            self.search.clear();
            self.view = 1;
            self.en = false;
        }
        self.tabs.retain(|k| tree.entry(k).is_ok());
        self.pins.retain(|k| self.tabs.contains(k));
        if tree.entry(&self.active).is_err() {
            self.active = tree
                .entries
                .iter()
                .find(|e| e.kind != "chapter")
                .map(|e| e.id.clone())
                .unwrap_or_default();
        }
        self.rows = Rows::default();
        self.tree = Some(tree);
        self.read(ws)
    }

    fn read(&mut self, ws: &Workspace) -> Result<()> {
        self.preview_due = None;
        self.preview_job = None;
        self.schedule = Schedule::Idle;
        self.page = None;
        let Some(tree) = &self.tree else {
            return Ok(());
        };
        if self.active.is_empty() {
            return Ok(());
        }
        let doc = Document::load(ws, tree.entry(&self.active)?, self.en)?;
        let mut edit = Editor::from_text(ws, &doc.item, Some(doc.text.clone()), doc.text.clone())?;
        if self.en {
            edit.instruction="Translate sourceMarkdown to English. Preserve all component tags, API identifiers, links and code.".into();
        }
        if !self.tabs.contains(&self.active) {
            self.tabs.push(self.active.clone());
        }
        self.page = Some((doc, Box::new(edit)));
        Ok(())
    }

    fn save(&mut self, ws: &Workspace) -> Result<()> {
        let tree = self
            .tree
            .as_ref()
            .ok_or(l("请重新加载", "Reload the site"))?;
        let (doc, e) = self.page.as_mut().ok_or(l("请选择页面", "Select a page"))?;
        if self.preview_due.is_some() || self.preview_job.is_some() {
            tree.references(&api_docs::parse(&e.source, &doc.item, &e.models)?)?;
        } else {
            tree.references(e.preview.as_ref().map_err(Clone::clone)?)?;
        }
        let conflict = l(
            "磁盘内容已变化，请复制草稿后重新加载",
            "Files changed. Copy your draft and reload.",
        );
        if doc.version != Document::load(ws, &doc.entry, doc.en)?.version
            || Outline::load(ws, &tree.id)? != *tree
        {
            return Err(conflict.into());
        }
        doc.store(ws, &e.source)?;
        // 保留编辑器和正在进行的操作，只更新下一次保存所需的磁盘基线。
        let saved = Document::load(ws, &doc.entry, doc.en)?;
        if saved.text != e.source {
            return Err(conflict.into());
        }
        *doc = saved;
        e.original = Some(e.source.clone());
        e.dirty = false;
        e.confirm = false;
        self.schedule = Schedule::Idle;
        Ok(())
    }

    pub(in crate::desk) fn flush(&mut self, ws: &Workspace) -> bool {
        if self.schedule == Schedule::Failed || !self.dirty() {
            return false;
        }
        if let Err(err) = self.save(ws) {
            self.schedule = Schedule::Failed;
            self.message = notice(&err).into_owned();
            return false;
        }
        self.message.clear();
        true
    }

    fn act(
        &mut self,
        ws: &Workspace,
        action: Action,
        writable: Result<()>,
        panel: &mut Panel,
    ) -> Result<bool> {
        self.message.clear();
        let tree = self
            .tree
            .as_ref()
            .ok_or(l("请重新加载", "Reload the site"))?;
        match action {
            Action::Save => {
                writable?;
                self.save(ws)
                    .inspect_err(|_| self.schedule = Schedule::Failed)?;
                self.message = tr("文档已保存").into();
                return Ok(true);
            }
            Action::Reload => {
                let id = tree.id.clone();
                self.load(ws, &id)?;
            }
            Action::View(view, en) if en == self.en => self.view = view,
            _ if self.dirty() => {
                return Err(l(
                    "请先保存或放弃当前修改",
                    "Save or discard your changes first",
                )
                .into());
            }
            Action::View(view, en) => {
                self.en = en;
                self.view = view;
                self.read(ws)?;
            }
            Action::Back => {
                *self = Self {
                    last_site: Some(tree.id.clone()),
                    ..Default::default()
                };
            }
            Action::Close(i) => {
                self.tabs.remove(i);
                self.active = self.tabs[i.min(self.tabs.len() - 1)].clone();
                self.read(ws)?;
            }
            Action::Open(id) => {
                self.active = id;
                self.read(ws)?;
            }
            Action::Site(id) => {
                self.form = None;
                self.pick = None;
                self.load(ws, &id)?;
            }
            Action::Apply(mut next, active) => {
                writable?;
                next.save(ws)?;
                self.form = None;
                self.pick = None;
                self.search.clear();
                self.active = active;
                self.load(ws, &next.id)?;
                return Ok(true);
            }
            Action::Publish => panel.show_book(tree),
        }
        Ok(false)
    }

    pub(in crate::desk) fn open_file(&mut self, ws: &Workspace, file: &str) -> Result<()> {
        if self.dirty() {
            return Err(l("请先保存当前修改", "Save your edits first").into());
        }
        for id in book::sites(ws)? {
            let tree = Outline::load(ws, &id)?;
            let en = file.starts_with("docs/en/");
            let page = tree
                .entries
                .iter()
                .find(|e| e.kind != "chapter" && e.file(en) == file);
            if tree.file() == file || page.is_some() {
                self.load(ws, &id)?;
                if let Some(e) = page {
                    self.active = e.id.clone();
                    self.en = en;
                    self.view = if en { 3 } else { 1 };
                    self.read(ws)?;
                }
                self.open = true;
                self.form = None;
                self.pick = None;
                self.search.clear();
                return Ok(());
            }
        }
        Err(l("此文档未加入任何站点", "This page is outside all sites").into())
    }

    pub(in crate::desk) fn render(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        save: bool,
        writable: Result<()>,
        panel: &mut Panel,
    ) -> bool {
        let mut t = ui.theme();
        if !t.is_dark() {
            t.surface = cpui::Color::hex(0xffffff);
            t.muted = cpui::Color::hex(0xeff2f7);
            t.foreground = cpui::Color::hex(0x202b3d);
            t.muted_foreground = cpui::Color::hex(0x52627a);
            t.border = cpui::Color::hex(0xe1e6ee);
        }
        ui.with_theme(t, |ui| self.workspace(ui, ws, save, writable, panel))
    }

    fn workspace(
        &mut self,
        ui: &mut Ui<'_>,
        ws: &Workspace,
        save: bool,
        writable: Result<()>,
        panel: &mut Panel,
    ) -> bool {
        if (self.tree.is_none() || self.refresh)
            && !self.dirty()
            && self.pick.is_none()
            && self.form.is_none()
            && !self
                .page
                .as_ref()
                .is_some_and(|(_, e)| e.task.is_some() || e.suggestion.is_some() || e.assist)
        {
            self.refresh = false;
            let id = self
                .tree
                .as_ref()
                .map(|t| t.id.clone())
                .or_else(|| self.last_site.take())
                .unwrap_or_else(|| "main".into());
            if let Err(err) = self.load(ws, &id) {
                self.message = notice(&err).into_owned()
            }
        }
        let mut action = save.then_some(Action::Save);
        let t = ui.theme();
        let width = (ui.available_width() * 0.21).clamp(222., 290.);
        ui.row().fill().bg(t.border).gap(1).children(|ui| {
            ui.column()
                .w(width)
                .h_fill()
                .bg(t.surface.mix(t.muted, 0.46))
                .px(10)
                .gap(9)
                .children(|ui| {
                    self.sidebar(ui, ws, &mut action);
                });
            let mut editor_theme = t;
            editor_theme.font_size = 14.;
            editor_theme.font_size_sm = 13.;
            editor_theme.control_height_sm = 28.;
            let content = |ui: &mut Ui<'_>| {
                self.header(ui, &mut action);
                line(ui);
                if self.page.is_some() {
                    ui.key(&format!("{}-{}", self.active, self.en), |ui| {
                        self.editor(ui, ws, &mut action)
                    });
                } else {
                    ui.column().fill().center().children(|ui| {
                        ui.text(l(
                            "从站点大纲添加文档或选择接口",
                            "Add a page or choose APIs in the outline",
                        ))
                        .muted();
                    });
                }
                line(ui);
                ui.row()
                    .w_fill()
                    .h(31)
                    .px(14)
                    .gap(9)
                    .items_center()
                    .children(|ui| {
                        ui.icon(I::GitBranch).size(14).text_color(dim(t));
                        ui.text(ws.branch().unwrap_or(l("本地", "Local")))
                            .text_sm()
                            .muted();
                        if let Some((doc, e)) = &self.page {
                            ui.text(doc.entry.file(doc.en))
                                .mono()
                                .text_sm()
                                .muted()
                                .w_fill()
                                .truncate();
                            let msg = if !self.message.is_empty() {
                                &self.message
                            } else if !e.status.is_empty() {
                                &e.status
                            } else if let Err(err) = &e.preview {
                                err
                            } else if e.dirty {
                                l("未保存", "Unsaved")
                            } else if doc.exists {
                                l("已保存", "Saved")
                            } else {
                                l("草稿", "Draft")
                            };
                            ui.text(msg).text_sm().truncate().tooltip(msg);
                        } else {
                            ui.text(&self.message)
                                .w_fill()
                                .truncate()
                                .tooltip(&self.message);
                        }
                        ui.text("Markdown   UTF-8").muted().text_sm();
                    });
            };
            ui.column().fill().bg(t.surface).children(|ui| {
                ui.with_theme(editor_theme, content);
            });
        });
        let mut saved = false;
        if !self.auto_save || !self.dirty() {
            self.schedule = Schedule::Idle;
        } else if !matches!(action, Some(Action::Reload | Action::Save)) {
            let now = ui.input().time.unwrap_or_else(Instant::now);
            if self.schedule == Schedule::Idle {
                self.schedule = Schedule::Due(now + autosave::DELAY);
            }
            let leaving = match action {
                None => false,
                Some(Action::View(_, en)) => en != self.en,
                _ => true,
            };
            if self.schedule == Schedule::Failed && leaving {
                return false;
            }
            if !ui.input().preedit.is_empty() || self.page.as_ref().is_some_and(|(_, e)| e.confirm)
            {
                if self.schedule != Schedule::Failed {
                    self.schedule = Schedule::Idle;
                }
            } else if let Schedule::Due(due) = self.schedule {
                if !leaving && due > now {
                    ui.request_repaint_after(due - now);
                } else if let Err(err) = &writable {
                    self.message = notice(err).into_owned();
                    ui.request_repaint_after(autosave::DELAY);
                    return false;
                } else {
                    saved = self.flush(ws);
                    ui.request_repaint();
                    if !saved {
                        return false;
                    }
                }
            }
        }
        if let Some(a) = action {
            match self.act(ws, a, writable, panel) {
                Ok(changed) => {
                    ui.request_repaint();
                    return changed || saved;
                }
                Err(e) => {
                    self.message = notice(&e).into_owned();
                    ui.request_repaint()
                }
            }
        }
        saved
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>, ws: &Workspace, action: &mut Option<Action>) {
        let t = ui.theme();
        let inset = ui.title_bar_insets().left;
        ui.row()
            .w_fill()
            .h(46)
            .pl(inset)
            .items_center()
            .drag_window()
            .children(|ui| {
                if ui
                    .button(l("返回接口", "Back to API"))
                    .ghost()
                    .small()
                    .icon(I::ArrowLeft)
                    .clicked()
                {
                    if self.tree.is_none() {
                        self.open = false;
                    } else {
                        *action = Some(Action::Back);
                    }
                }
            });
        if !self.open {
            return;
        }
        let label = self
            .tree
            .as_ref()
            .map(|t| {
                if english() && !t.en.is_empty() {
                    t.en.as_str()
                } else {
                    &t.title
                }
            })
            .unwrap_or(&ws.manifest.name);
        ui.row().w_fill().px(3).items_center().children(|ui| {
            let b = ui
                .button(label.chars().take(22).collect::<String>())
                .small()
                .ghost()
                .icon_end(I::ChevronDown)
                .tooltip(label)
                .response();
            ui.dropdown_menu(&b).children(|ui| {
                for (k, s) in &self.sites {
                    if ui.menu_item(s).clicked() {
                        *action = Some(Action::Site(k.clone()))
                    }
                }
                if let Some(o) = &self.tree
                    && ui
                        .menu_item(l("站点名称", "Site name"))
                        .icon(I::Gear)
                        .clicked()
                {
                    self.form = Some(Entry {
                        id: o.id.clone(),
                        kind: "site".into(),
                        title: o.title.clone(),
                        en: o.en.clone(),
                    });
                    self.pick = None;
                }
                if ui
                    .menu_item(l("新建站点", "New site"))
                    .icon(I::Plus)
                    .clicked()
                {
                    self.form = Some(Entry {
                        id: id("site"),
                        kind: "site".into(),
                        title: String::new(),
                        en: String::new(),
                    });
                    self.pick = None;
                }
            });
        });
        let Some(tree) = &self.tree else { return };
        ui.row()
            .w_fill()
            .h(33)
            .items_center()
            .bg(t.muted)
            .rounded(7)
            .gap(6)
            .px(9)
            .children(|ui| {
                ui.icon(I::Search).size(14).text_color(dim(t));
                let search = l("搜索文档或接口", "Search pages or APIs");
                ui.text_input(&mut self.search)
                    .unframed()
                    .small()
                    .placeholder(search)
                    .aria_label(search)
                    .w_fill();
            });
        if self.pick.is_some() {
            self.rows
                .update(ws, tree, &self.search, &self.folded, self.pick.as_ref());
            self.picker(ui, ws, action);
            return;
        }
        // 展开章节后，等虚拟列表按新行数完成布局再滚动。
        let reveal = std::mem::take(&mut self.rows.reveal);
        ui.row().w_fill().h(28).items_center().px(4).children(|ui| {
            ui.text(l("站点大纲", "Site outline"))
                .text_sm()
                .truncate()
                .w_fill();
            let collapse = tool(ui, I::CollapseAll, tr("全部折叠"));
            let expand = tool(ui, I::ExpandAll, tr("全部展开"));
            if collapse || expand {
                for e in tree.entries.iter().filter(|e| e.kind == "chapter") {
                    if collapse {
                        self.folded.insert(e.id.clone());
                    } else {
                        self.folded.remove(&e.id);
                    }
                }
                self.search.clear();
                self.rows.version = None;
            }
            if tool(ui, I::Locate, l("定位当前文档", "Locate current page"))
                && let Some(i) = tree.entries.iter().position(|e| e.id == self.active)
            {
                if let Some(chapter) = tree.entries[..i].iter().rev().find(|e| e.kind == "chapter")
                    && self.folded.remove(&chapter.id)
                {
                    self.rows.version = None;
                }
                self.search.clear();
                self.rows.reveal = true;
                ui.request_repaint();
            }
            if tool(
                ui,
                I::Gear,
                l("选择集合和接口", "Choose collections and APIs"),
            ) {
                self.pick = Some(
                    tree.entries
                        .iter()
                        .filter(|e| e.kind == "api")
                        .map(|e| e.id.clone())
                        .collect(),
                );
                self.search.clear();
                self.form = None;
            }
            let title = l("新建章节或文档", "New chapter or page");
            let add = ui
                .button(title)
                .small()
                .ghost()
                .icon(I::Plus)
                .icon_only()
                .tooltip(title)
                .response();
            ui.dropdown_menu(&add).children(|ui| {
                for (kind, name, icon) in [
                    ("page", l("新建文档", "New page"), I::FileText),
                    ("chapter", l("新建章节", "New chapter"), I::Folder),
                ] {
                    if ui.menu_item(name).icon(icon).clicked() {
                        self.form = Some(Entry {
                            id: id(kind),
                            kind: kind.into(),
                            title: String::new(),
                            en: String::new(),
                        });
                    }
                }
            });
        });
        if let Some(f) = &mut self.form {
            let mut cancel = false;
            ui.column()
                .w_fill()
                .p(6)
                .gap(6)
                .bg(t.muted)
                .rounded(8)
                .children(|ui| {
                    ui.text_input(&mut f.title)
                        .small()
                        .w_fill()
                        .placeholder(l("中文标题", "Chinese title"))
                        .aria_label(l("中文标题", "Chinese title"));
                    ui.text_input(&mut f.en)
                        .small()
                        .w_fill()
                        .placeholder(l("英文标题", "English title"))
                        .aria_label(l("英文标题", "English title"));
                    ui.row().w_fill().gap(6).children(|ui| {
                        ui.spacer();
                        cancel = ui.button(tr("取消")).small().ghost().clicked();
                        if ui
                            .button(l("完成", "Done"))
                            .small()
                            .primary()
                            .disabled(f.title.trim().is_empty())
                            .clicked()
                        {
                            let mut next = tree.clone();
                            let mut active = self.active.clone();
                            if f.kind == "site" {
                                if f.id != tree.id {
                                    next = Outline::new(&f.id, &f.title)
                                }
                                next.title = f.title.clone();
                                next.en = f.en.clone();
                            } else if let Some(e) = next.entries.iter_mut().find(|e| e.id == f.id) {
                                *e = f.clone()
                            } else {
                                if f.kind == "page" {
                                    active = f.id.clone()
                                }
                                next.entries.push(f.clone());
                            }
                            *action = Some(Action::Apply(next, active));
                        }
                    });
                });
            if cancel {
                self.form = None
            }
        }
        self.rows.update(ws, tree, &self.search, &self.folded, None);
        let list = ui
            .list(self.rows.outline.len())
            .fill()
            .row_height(28)
            .scroll_smooth()
            .show(|ui, row| {
                let (i, idx, grouped) = self.rows.outline[row];
                let e = &tree.entries[i];
                let item = idx.map(|n| &ws.items[n]);
                let chapter = e.kind == "chapter";
                let hidden = self.folded.contains(&e.id) && self.search.trim().is_empty();
                let active = self.active == e.id;
                let bg = if active {
                    selected(t)
                } else {
                    t.surface.mix(t.muted, 0.46)
                };
                let row = ui
                    .row()
                    .w_fill()
                    .h(26)
                    .pl(if grouped && !chapter { 24 } else { 9 })
                    .pr(2)
                    .gap(7)
                    .items_center()
                    .rounded(7)
                    .bg(bg)
                    .hover(|s| s.bg(if active { bg } else { t.muted }));
                let (menu, r) = row.children_with_response(|ui| {
                    if let Some(d) = item {
                        shell::method_label(ui, &d.request.method);
                    } else {
                        ui.icon(if chapter {
                            if hidden {
                                I::ChevronRight
                            } else {
                                I::ChevronDown
                            }
                        } else {
                            I::FileText
                        })
                        .size(15)
                        .text_color(if active { blue(t) } else { dim(t) });
                    }
                    ui.text(e.name(english()))
                        .w_fill()
                        .truncate()
                        .when(active, |text| text.text_color(blue(t)))
                        .when(chapter, |text| text.font_medium());
                    ui.button(format!("{} · {}", tr("更多"), e.title))
                        .ghost()
                        .small()
                        .icon(I::More)
                        .tooltip(tr("更多"))
                        .icon_only()
                        .response()
                });
                if r.clicked() && !menu.clicked() {
                    if chapter {
                        self.rows.version = None;
                        toggle(&mut self.folded, &e.id)
                    } else {
                        *action = Some(Action::Open(e.id.clone()))
                    }
                }
                ui.dropdown_menu(&menu).children(|ui| {
                    if ui.menu_item(l("修改标题", "Edit titles")).clicked() {
                        self.form = Some(e.clone())
                    }
                    if e.kind == "api"
                        && ui
                            .menu_item(l("复制接口引用", "Copy API reference"))
                            .clicked()
                    {
                        ui.copy_text(format!("<Api ref=\"{}\" />", e.id));
                    }
                    if e.kind == "page"
                        && ui.menu_item(l("复制文档链接", "Copy page link")).clicked()
                    {
                        ui.copy_text(format!("[{}](./{}.md)", e.name(english()), e.id));
                    }
                    for (j, title) in [
                        (i.wrapping_sub(1), l("上移", "Move up")),
                        (i + 1, l("下移", "Move down")),
                    ] {
                        if j < tree.entries.len() && ui.menu_item(title).clicked() {
                            let mut next = tree.clone();
                            next.entries.swap(i, j);
                            *action = Some(Action::Apply(next, self.active.clone()));
                        }
                    }
                    if ui
                        .menu_item(l("从大纲移除", "Remove from outline"))
                        .clicked()
                    {
                        let mut next = tree.clone();
                        next.entries.remove(i);
                        *action = Some(Action::Apply(next, self.active.clone()));
                    }
                });
            });
        if reveal
            && let Some(row) = self
                .rows
                .outline
                .iter()
                .position(|&(i, _, _)| tree.entries[i].id == self.active)
        {
            ui.scroll_to_row(&list, row);
        }
    }

    fn picker(&mut self, ui: &mut Ui<'_>, ws: &Workspace, action: &mut Option<Action>) {
        let picked = self.pick.as_mut().unwrap();
        let mut cancel = false;
        let q = self.search.trim();
        ui.row()
            .w_fill()
            .h(29)
            .items_center()
            .gap(4)
            .children(|ui| {
                ui.text(format!("{} {}", l("已选", "Selected"), picked.len()))
                    .font_semibold();
                ui.spacer();
                cancel = ui.button(tr("取消")).small().ghost().clicked();
                if ui.button(l("完成", "Done")).small().primary().clicked() {
                    let mut next = self.tree.as_ref().unwrap().clone();
                    next.entries
                        .retain(|e| e.kind != "api" || picked.contains(&e.id));
                    let old: BTreeSet<_> = next.entries.iter().map(|e| e.id.clone()).collect();
                    let mut additions: BTreeMap<&str, Vec<Entry>> = BTreeMap::new();
                    for d in ws.items.iter().filter(|d| {
                        !d.deleted
                            && d.kind == "Operation"
                            && picked.contains(&d.id)
                            && !old.contains(&d.id)
                    }) {
                        additions.entry(&d.service).or_default().push(Entry::api(d));
                    }
                    for c in &ws.manifest.services {
                        let Some(added) = additions.remove(c.id.as_str()) else {
                            continue;
                        };
                        let group = format!("collection_{}", c.id);
                        let end = if let Some(i) = next.entries.iter().position(|e| e.id == group) {
                            (i + 1..next.entries.len())
                                .find(|j| next.entries[*j].kind == "chapter")
                                .unwrap_or(next.entries.len())
                        } else {
                            next.entries.push(Entry {
                                id: group,
                                kind: "chapter".into(),
                                title: c.name.clone(),
                                en: String::new(),
                            });
                            next.entries.len()
                        };
                        next.entries.splice(end..end, added);
                    }
                    for i in (0..next.entries.len()).rev() {
                        let e = &next.entries[i];
                        if e.kind == "chapter"
                            && e.id.starts_with("collection_")
                            && next.entries.get(i + 1).is_none_or(|d| d.kind == "chapter")
                        {
                            next.entries.remove(i);
                        }
                    }
                    *action = Some(Action::Apply(next, self.active.clone()));
                }
            });
        ui.list(self.rows.choices.len())
            .fill()
            .row_height(32)
            .show(|ui, row| {
                let (g, index) = self.rows.choices[row];
                let c = &ws.manifest.services[g];
                let items = &self.rows.groups[g];
                let n = &mut self.rows.counts[g];
                if let Some(i) = index {
                    let d = &ws.items[i];
                    let mut checked = picked.contains(&d.id);
                    ui.row()
                        .w_fill()
                        .pl(34)
                        .items_center()
                        .h(30)
                        .children(|ui| {
                            if ui
                                .checkbox(&mut checked, format!("{}  {}", d.request.method, d.name))
                                .tooltip(&d.request.path)
                                .changed()
                            {
                                if checked {
                                    picked.insert(d.id.clone());
                                    *n += 1
                                } else {
                                    picked.remove(&d.id);
                                    *n -= 1
                                }
                            }
                        });
                } else {
                    let mut all = *n == items.len();
                    let folded = self.folded.contains(&c.id) && q.is_empty();
                    ui.row()
                        .w_fill()
                        .gap(6)
                        .items_center()
                        .h(30)
                        .children(|ui| {
                            if tool(
                                ui,
                                if folded {
                                    I::ChevronRight
                                } else {
                                    I::ChevronDown
                                },
                                &format!("{} · {}", l("展开或收起", "Toggle"), c.name),
                            ) {
                                toggle(&mut self.folded, &c.id);
                                self.rows.version = None;
                            }
                            if ui
                                .checkbox(&mut all, &c.name)
                                .indeterminate(*n < items.len() && *n > 0)
                                .changed()
                            {
                                for &i in items {
                                    let id = &ws.items[i].id;
                                    if all {
                                        picked.insert(id.clone());
                                    } else {
                                        picked.remove(id);
                                    }
                                }
                                *n = if all { items.len() } else { 0 };
                            }
                            ui.spacer();
                            ui.text(format!("{n}/{}", items.len())).text_sm().muted();
                        });
                }
            });
        if cancel {
            self.pick = None;
            self.search.clear()
        }
    }

    fn header(&mut self, ui: &mut Ui<'_>, action: &mut Option<Action>) {
        let right = shell::title_right(ui, 350.);
        let width = ui.available_width() - right;
        let current = self
            .tabs
            .iter()
            .position(|k| k == &self.active)
            .unwrap_or(0);
        let bar = shell::TabBar {
            available: width - 220.,
            compact: width < 490.,
            active: current,
        };
        ui.row()
            .w_fill()
            .h(48)
            .pl(13)
            .pr(right + 13.)
            .gap(4)
            .items_center()
            .drag_window()
            .children(|ui| {
                let mut close = None;
                if let Some(tree) = &self.tree {
                    let change = bar.show(
                        ui,
                        &self.tabs,
                        self.pins.len(),
                        String::as_str,
                        |ui, i, r, pos| {
                            let pinned = pos.pinned;
                            let k = &self.tabs[i];
                            let Ok(e) = tree.entry(k) else { return false };
                            let title = e.name(english());
                            let x = shell::Tab {
                                label: title,
                                icon: (!pinned).then_some(if e.kind == "api" {
                                    I::Code
                                } else {
                                    I::FileText
                                }),
                                active: i == current,
                                dirty: i == current && self.dirty(),
                                close: (self.tabs.len() > 1).then_some(l("关闭文档", "Close page")),
                            }
                            .show(ui, r, pos);
                            ui.tooltip(r, title);
                            if x {
                                close = Some(i)
                            } else if r.clicked() && i != current {
                                *action = Some(Action::Open(k.clone()))
                            }
                            ui.context_menu(r).children(|ui| {
                                let label = if pinned {
                                    "取消固定"
                                } else {
                                    "固定标签"
                                };
                                ui.menu_item(tr(label)).clicked()
                            }) == Some(true)
                        },
                    );
                    if let Some(change) = change {
                        change.apply(&mut self.tabs, &mut self.pins, String::as_str);
                        ui.request_repaint();
                    }
                    let b = ui
                        .button(tr("标签"))
                        .small()
                        .ghost()
                        .icon(I::ChevronDown)
                        .icon_only()
                        .tooltip(tr("所有标签"))
                        .response();
                    ui.dropdown_menu(&b).children(|ui| {
                        for (i, k) in self.tabs.iter().enumerate() {
                            if let Ok(e) = tree.entry(k)
                                && ui
                                    .menu_item(e.name(english()))
                                    .checked(i == current)
                                    .clicked()
                                && i != current
                            {
                                *action = Some(Action::Open(k.clone()))
                            }
                        }
                    });
                }
                if let Some(i) = close {
                    if i == current {
                        *action = Some(Action::Close(i));
                    } else {
                        self.tabs.remove(i);
                    }
                }
                ui.spacer();
                if ui
                    .button(l("预览与导出", "Preview & export"))
                    .small()
                    .primary()
                    .icon(I::ArrowUpRight)
                    .clicked()
                {
                    *action = Some(Action::Publish);
                }
            });
    }

    fn editor(&mut self, ui: &mut Ui<'_>, ws: &Workspace, action: &mut Option<Action>) {
        let tree = self.tree.as_ref().unwrap();
        let (doc, e) = self.page.as_mut().unwrap();
        // 连续输入只解析最后一版。结果归属当前页面，旧任务不能覆盖新草稿。
        if let Some(rx) = &self.preview_job {
            match rx.try_recv() {
                Ok((source, preview)) => {
                    if source == e.source {
                        e.preview = preview;
                        self.preview_due = None
                    }
                    self.preview_job = None
                }
                Err(TryRecvError::Disconnected) => {
                    self.preview_job = None;
                    self.preview_due = Some(Instant::now())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if matches!(self.view, 1 | 2)
            && self.preview_job.is_none()
            && let Some(due) = self.preview_due
        {
            let wait = due.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                let (tx, rx) = mpsc::channel();
                let wake = ui.waker();
                let (item, models, source) = (doc.item.clone(), e.models.clone(), e.source.clone());
                self.preview_job = Some(rx);
                self.preview_due = None;
                std::thread::spawn(move || {
                    let preview = api_docs::parse(&source, &item, &models);
                    let _ = tx.send((source, preview));
                    wake.wake();
                });
            } else {
                ui.request_repaint_after(wait)
            }
        }
        let t = ui.theme();
        let compact = ui.available_width() < if english() { 985. } else { 820. };
        let names = [
            l("源码", "Source"),
            l("分栏", "Split"),
            l("预览", "Preview"),
            l("翻译对照", "Translate"),
        ];
        let mut view = self.view;
        ui.row().w_fill().h(46).items_center().px(12).gap(4).children(|ui|{
            if !compact{
                ui.text(l("站点大纲","Site outline")).muted();
                ui.icon(I::ChevronRight).size(13).text_color(dim(t));
                ui.text(doc.entry.name(english())).font_semibold().w_fill().truncate();
            }
            crate::desk::editor::tabs(ui,&mut view,&names,4);
            if view!=self.view{*action=Some(Action::View(view,view==3||self.en))}
            if compact{ui.spacer()}
            let lang=ui.button(if self.en{"English"}else{"简体中文"}).small().ghost().icon(I::Globe).icon_end(I::ChevronDown).response();
            ui.dropdown_menu(&lang).children(|ui|{
                for (en,name) in [(false,"简体中文"),(true,"English")]{
                    if ui.menu_item(name).clicked(){
                        *action=Some(Action::View(if !en && view==3{1}else{view},en))
                    }
                }
            });
            let label=if doc.en{l("AI 翻译","AI translate")}else{l("AI 润色","AI edit")};
            let ai_btn=ui.button(label).small().ghost().icon(I::Sparkle).tooltip(label);
            let ai_btn=(if compact{ai_btn.icon_only()}else{ai_btn}).response();
            ui.dropdown_menu(&ai_btn).children(|ui|{
                if ui.menu_item(l("复制 AI 指令（CLI）","Copy CLI prompt")).icon(I::Copy).clicked(){
                    let exe=ai::cli().ok().filter(|p|p.is_file()).unwrap_or_else(||PathBuf::from("wingapi"));
                    let cli = format!("{} docs", wingapi_app::automation::command(&exe, &ws.root));
                    let id=&doc.entry.id;
                    let flags=format!("--site {} --lang {}",tree.id,if doc.en{"en"}else{"zh-CN"});
                    let task=if doc.en{l("根据 sourceMarkdown 更新英文译文。","Translate sourceMarkdown into English.")}else{l("完善中文文档。","Improve the Chinese documentation.")};
                    let rules=l("保留组件、代码和链接，不编造业务规则。将 Markdown 经标准输入传入，用 get 返回的 version 替换 VERSION。展示差异并等我确认后再去掉 --dry-run。","Preserve tags, code and links. Do not invent rules. Pipe Markdown via stdin and use the version from get. Show a diff and wait for confirmation before removing --dry-run.");
                    ui.copy_text(format!("{task} {rules}\n{cli} get {id} {flags}\n{cli} preview {id} - {flags}\n{cli} set {id} - --if-match VERSION --dry-run {flags}"));
                    self.message=l("已复制 AI 指令","CLI prompt copied").into();
                }
                if ui.menu_item(l("本机模型 · Ollama","Local model · Ollama")).icon(I::Sparkle).clicked(){
                    e.assist=!e.assist;
                }
            });
            if !self.auto_save && ui.button(if doc.en{l("保存译文","Save")}else{tr("保存")}).small().link().clicked(){*action=Some(Action::Save)}
            let more=ui.button(tr("更多")).icon(I::More).icon_only().tooltip(tr("更多")).small().ghost().response();
            ui.dropdown_menu(&more).children(|ui|{
                if ui.menu_item(tr("复制源码")).clicked(){ui.copy_text(e.source.clone())}
                if ui.menu_item(if e.dirty{l("放弃修改…","Discard edits…")}else{l("重新加载","Reload")}).icon(I::Refresh).clicked(){
                    if e.dirty{e.confirm=true}else{*action=Some(Action::Reload)}
                }
            });
        });
        line(ui);
        if e.confirm {
            ui.row()
                .w_fill()
                .gap(7)
                .items_center()
                .px(12)
                .h(36)
                .children(|ui| {
                    ui.text(l("放弃未保存的修改？", "Discard unsaved edits?"));
                    if ui.button(tr("取消")).small().ghost().clicked() {
                        e.confirm = false
                    }
                    if ui
                        .button(l("放弃修改", "Discard"))
                        .small()
                        .danger()
                        .clicked()
                    {
                        *action = Some(Action::Reload)
                    }
                });
        }
        if e.assist || e.task.is_some() {
            ui.column().w_fill().px(16).children(|ui| {
                e.assistant(
                    ui,
                    &doc.item,
                    Some(doc.en),
                    doc.en.then_some(doc.source.as_str()),
                )
            });
        }
        if e.suggestion.is_some() {
            ui.column()
                .fill()
                .px(16)
                .children(|ui| e.review(ui, &doc.item));
            if e.suggestion.is_none() && e.dirty {
                self.message.clear();
                self.schedule = Schedule::Idle;
            }
            return;
        }
        let mut edit = |ui: &mut Ui<'_>, e: &mut Editor| {
            ui.column().fill().px(22).py(17).gap(16).children(|ui| {
                if self.view == 3 {
                    ui.row()
                        .w_fill()
                        .gap(10)
                        .items_center()
                        .h(28)
                        .children(|ui| {
                            ui.text("English").font_semibold();
                            if doc.stale || !doc.exists {
                                ui.column()
                                    .px(8)
                                    .py(3)
                                    .rounded(5)
                                    .bg(t.surface.mix(t.warning, 0.12))
                                    .children(|ui| {
                                        ui.text(if doc.stale {
                                            l("原文已变更 · 待更新", "Source changed")
                                        } else {
                                            l("待翻译", "Not translated")
                                        })
                                        .text_sm()
                                        .text_color(t.warning);
                                    });
                            }
                        });
                }
                if ui
                    .textarea(&mut e.source)
                    .unframed()
                    .mono()
                    .w_fill()
                    .h_fill()
                    .aria_label(if doc.en {
                        l("英文译文", "English translation")
                    } else {
                        tr("文档源码")
                    })
                    .changed()
                {
                    e.dirty = e.original.as_ref() != Some(&e.source);
                    self.schedule = Schedule::Idle;
                    e.confirm = false;
                    e.status.clear();
                    self.preview_due = Some(Instant::now() + Duration::from_millis(90));
                    ui.request_repaint_after(Duration::from_millis(90));
                    self.message.clear()
                }
            });
        };
        let preview = |ui: &mut Ui<'_>, e: &Editor| {
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(23).gap(14).children(|ui| {
                    if doc.entry.kind == "api" {
                        ui.text(doc.entry.name(doc.en))
                            .font_semibold()
                            .text_size(22);
                        ui.text(format!(
                            "{}   {}",
                            doc.item.request.method,
                            book::public_path(&doc.item.request.path)
                        ))
                        .mono()
                        .text_color(blue(t))
                        .w_fill()
                        .selectable();
                        line(ui);
                    }
                    match &e.preview {
                        Ok(blocks) => {
                            for b in blocks {
                                if let Some(k) = book::reference(b) {
                                    match tree.entry(k) {
                                        Ok(d) => {
                                            ui.text(format!("{}  ›", d.name(doc.en)))
                                                .text_color(blue(t));
                                        }
                                        Err(err) => {
                                            ui.text(err).text_color(t.danger);
                                        }
                                    }
                                } else {
                                    render_block(ui, b)
                                }
                            }
                        }
                        Err(err) => {
                            ui.text(notice(err)).w_fill().text_color(t.danger);
                        }
                    }
                });
            });
        };
        match self.view {
            0 => edit(ui, e),
            2 => preview(ui, e),
            _ => {
                ui.row().fill().gap(1).bg(t.border).children(|ui| {
                    ui.column()
                        .fill()
                        .bg(t.surface.mix(t.muted, 0.28))
                        .children(|ui| {
                            if self.view == 3 {
                                ui.column().fill().px(22).py(17).gap(16).children(|ui| {
                                    ui.row()
                                        .w_fill()
                                        .h(28)
                                        .items_center()
                                        .gap(9)
                                        .children(|ui| {
                                            ui.text("简体中文").font_semibold();
                                            ui.text(l("原文", "Source")).muted().text_sm();
                                            ui.spacer();
                                            ui.text(l("只读", "Read only")).muted().text_sm();
                                        });
                                    if doc.source.len() > 16384 {
                                        ui.textarea(&mut doc.source)
                                            .mono()
                                            .unframed()
                                            .read_only()
                                            .w_fill()
                                            .h_fill();
                                        return;
                                    }
                                    ui.scroll().fill().children(|ui| {
                                        ui.column().w_fill().gap(7).children(|ui| {
                                            for s in doc.source.lines() {
                                                let color = if s.starts_with('#') {
                                                    blue(t)
                                                } else if s.starts_with('<') {
                                                    t.success
                                                } else {
                                                    t.foreground
                                                };
                                                ui.text(s)
                                                    .mono()
                                                    .w_fill()
                                                    .text_color(color)
                                                    .selectable();
                                            }
                                        });
                                    });
                                });
                            } else {
                                edit(ui, e)
                            }
                        });
                    ui.column().fill().bg(t.surface).children(|ui| {
                        if self.view == 3 {
                            edit(ui, e)
                        } else {
                            preview(ui, e)
                        }
                    });
                });
            }
        }
    }
}
