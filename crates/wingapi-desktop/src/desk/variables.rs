//! 共享值、本地文件与系统钥匙串分开保存，私有存储在后台读写。
use super::*;
use std::collections::BTreeMap;
use wingapi_app::hooks::{LocalValues, env_key};
pub(super) use wingapi_app::storage::Storage;
use wingapi_app::storage::Store;
#[cfg(not(test))]
use wingapi_app::storage::{load_local, save_local};

pub(super) fn hint(storage: Storage) -> &'static str {
    tr(match storage {
        Storage::Shared => "明文写入 wingapi.yaml，可随 Git 提交。请勿共享真实密钥。",
        Storage::Project => {
            "明文写入项目的 .wingapi-local 目录，Git 默认忽略。强制添加或复制项目时仍可能泄露。"
        }
        Storage::Keychain => "保存在本机系统钥匙串，不写入项目，不随 Git 提交。",
        Storage::Template => "仅保留变量模板",
    })
}

fn git_ink(t: cpui::Theme) -> cpui::Color {
    cpui::Color::hex(if t.is_dark() { 0x85baff } else { 0x215bc2 })
}

pub(super) fn badge(ui: &mut Ui<'_>, storage: Storage) {
    let t = ui.theme();
    let (icon, label, ink) = if storage == Storage::Shared {
        (I::GitBranch, "Git", git_ink(t))
    } else {
        (I::Monitor, tr("本地"), t.success)
    };
    ui.row()
        .items_center()
        .gap(4)
        .px(7)
        .h(21)
        .rounded(5)
        .bg(t.surface.mix(ink, 0.10))
        .children(|ui| {
            ui.icon(icon).size(13).text_color(ink);
            ui.text(label)
                .text_sm()
                .font_medium()
                .text_color(ink)
                .tooltip(if storage == Storage::Shared {
                    tr("保存在项目文件中，可随 Git 提交")
                } else {
                    tr("仅在本地使用，不随项目提交")
                });
        });
}

pub(super) fn storage_menu(ui: &mut Ui<'_>, storage: &mut Storage) {
    let local = *storage != Storage::Shared;
    let mut t = ui.theme();
    t.secondary_foreground = if local { t.success } else { git_ink(t) };
    t.secondary = t.surface.mix(t.secondary_foreground, 0.10);
    let b = ui.with_theme(t, |ui| {
        ui.button(if local { tr("本地") } else { "Git" })
            .icon(if local { I::Monitor } else { I::GitBranch })
            .small()
            .icon_end(I::ChevronDown)
            .aria_label(tr("变量存储方式"))
            .response()
    });
    ui.dropdown_menu(&b).children(|ui| {
        for (choice, label) in [(Storage::Project, tr("本地")), (Storage::Shared, "Git")] {
            if ui.menu_item(label).checked(choice == *storage).clicked() {
                *storage = choice;
            }
        }
    });
}

pub(super) struct Vault {
    store: Store,
    tx: Option<mpsc::Sender<LocalValues>>,
    rx: Receiver<Result<Option<LocalValues>>>,
    pending: usize,
    pub loading: bool,
    pub unavailable: bool,
}
impl Vault {
    pub fn open(ws: &Workspace, dir: &Path) -> Self {
        let store = Store::new(ws, dir);
        let (_, rx) = mpsc::channel();
        let mut vault = Self {
            store,
            rx,
            tx: None,
            pending: 0,
            loading: false,
            unavailable: false,
        };
        if vault.store.exists() {
            vault.loading = true;
            vault.connect(true);
        }
        vault
    }
    fn connect(&mut self, load: bool) {
        let (tx, work) = mpsc::channel::<LocalValues>();
        let (out, rx) = mpsc::channel();
        let mut store = self.store.clone();
        self.rx = rx;
        self.tx = Some(tx);
        std::thread::spawn(move || {
            if load && out.send(store.load(load_local).map(Some)).is_err() {
                return;
            }
            while let Ok(data) = work.recv() {
                let r = store.save(data, save_local).map(|_| None);
                if out.send(r).is_err() {
                    break;
                }
            }
        });
    }
    pub fn busy(&self) -> bool {
        self.pending > 0 || self.loading
    }
    pub fn save(&mut self, data: &LocalValues) {
        if self.tx.is_none() {
            self.connect(false);
        }
        if self.tx.as_ref().unwrap().send(data.clone()).is_ok() {
            self.pending += 1
        }
    }
    pub fn poll(&mut self, ctx: &mut Context, msg: &mut String, ui: &mut Ui<'_>) {
        if !self.busy() {
            return;
        }
        match self.rx.try_recv() {
            Ok(result) => {
                if self.loading {
                    self.loading = false;
                    self.unavailable = result.is_err()
                } else {
                    self.pending -= 1
                }
                match result {
                    Ok(Some(local)) => ctx.local = local,
                    Ok(None) => {}
                    Err(e) if self.unavailable => *msg = e,
                    Err(e) => {
                        *msg = translated!(
                            "本地值未保存，修改仅在当前会话生效 · {e}",
                            "Local changes are only available in this session · {e}"
                        )
                    }
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(_) => {
                self.pending = 0;
                self.loading = false;
                self.unavailable = true;
                *msg = tr("本地变量存储不可用").into()
            }
        }
        if self.busy() {
            ui.request_repaint_after(std::time::Duration::from_millis(40));
        }
    }
}

// 测试使用独立的内存存储，避免访问开发者的登录钥匙串。
#[cfg(test)]
static TEST_VAULT: std::sync::Mutex<BTreeMap<String, Vec<u8>>> =
    std::sync::Mutex::new(BTreeMap::new());
#[cfg(test)]
fn save_local(key: &str, local: &LocalValues) -> Result<()> {
    let bytes = serde_json::to_vec(local).map_err(|e| e.to_string())?;
    TEST_VAULT.lock().unwrap().insert(key.to_string(), bytes);
    Ok(())
}
#[cfg(test)]
fn load_local(key: &str) -> Result<LocalValues> {
    let db = TEST_VAULT.lock().unwrap();
    serde_json::from_slice(db.get(key).ok_or("测试变量缺失")?).map_err(|e| e.to_string())
}

#[derive(Clone, Default)]
struct Row {
    key: String,
    shared: String,
    local: String,
    enabled: bool,
    shared_key: bool,
    storage: Storage,
    empty_override: bool,
}
impl Row {
    fn local_active(&self) -> bool {
        !self.local.is_empty() || self.empty_override
    }
}

#[derive(Clone)]
struct Group {
    fixed: Option<String>,
    name: String,
    rows: Vec<Row>,
}
impl Group {
    fn active_storage(&self, key: &str) -> Option<Storage> {
        let row = self.rows.iter().find(|r| r.enabled && r.key == key)?;
        if row.local_active() {
            Some(Storage::Project)
        } else {
            (!row.shared.is_empty()).then_some(Storage::Shared)
        }
    }

    fn read(name: &str, key: &str, shared: &Vars, local: &LocalValues) -> Self {
        let mut names: BTreeSet<_> = shared.keys().collect();
        let private = local.values.get(key);
        if let Some(v) = private {
            names.extend(v.keys());
        }
        let rows = names
            .into_iter()
            .map(|k| Row {
                key: k.clone(),
                shared: shared.get(k).cloned().unwrap_or_default(),
                shared_key: shared.contains_key(k),
                storage: if local.keychain.get(key).is_some_and(|keys| keys.contains(k)) {
                    Storage::Keychain
                } else {
                    Storage::Project
                },
                empty_override: private.and_then(|v| v.get(k)).is_some_and(String::is_empty),
                local: private.and_then(|v| v.get(k)).cloned().unwrap_or_default(),
                enabled: !local.disabled.get(key).is_some_and(|v| v.contains(k)),
            })
            .collect();
        Self {
            fixed: (!key.starts_with("env:") || key == "env:").then(|| key.into()),
            name: name.into(),
            rows,
        }
    }
}
#[derive(Default)]
pub(super) struct Table {
    filter: String,
    reveal: bool,
    pub edit_git: bool,
    edited_git: bool,
}

impl Table {
    pub fn git_authorized(&self) -> bool {
        self.edit_git || self.edited_git
    }
    fn paint(
        &mut self,
        ui: &mut Ui<'_>,
        g: &mut Group,
        hover: &mut trace::Hover,
        manifest: Option<&Manifest>,
    ) -> bool {
        let t = ui.theme();
        let only_local = g.fixed.as_deref() == Some("env:");
        let mut dirty = false;
        let compact = manifest.is_none() || ui.window_size().0 < 870.;
        ui.row()
            .h(30)
            .w_fill()
            .items_center()
            .gap(6)
            .children(|ui| {
                if manifest.is_some() || g.fixed.as_deref() == Some("") {
                    ui.text(if manifest.is_none() {
                        tr("全局变量")
                    } else {
                        tr("变量")
                    })
                    .font_semibold();
                    ui.text(g.rows.len().to_string()).text_sm().muted();
                }
                ui.spacer();
                ui.text_input(&mut self.filter)
                    .w(if compact { 114 } else { 156 })
                    .small()
                    .placeholder(tr("搜索变量"))
                    .aria_label(tr("搜索变量"));
                if tool(
                    ui,
                    if self.reveal { I::EyeOff } else { I::Eye },
                    tr("显示或隐藏变量值"),
                ) {
                    self.reveal = !self.reveal;
                }
                if ui.button(tr("添加变量")).small().icon(I::Plus).clicked() {
                    dirty |= g.insert("");
                    self.filter.clear();
                }
            });
        ui.row()
            .h(34)
            .w_fill()
            .items_center()
            .px(6)
            .gap(6)
            .rounded(6)
            .bg(t.muted)
            .children(|ui| {
                ui.text(tr("变量名")).text_sm().muted().w_fill();
                ui.row()
                    .w_fill()
                    .items_center()
                    .children(|ui| badge(ui, Storage::Project));
                if !only_local {
                    ui.row().w_fill().items_center().children(|ui| {
                        badge(ui, Storage::Shared);
                        ui.spacer();
                        let label = if self.edit_git {
                            tr("锁定 Git 值")
                        } else {
                            tr("编辑 Git 值")
                        };
                        let text = if compact && english() {
                            if self.edit_git { "Lock" } else { "Edit" }
                        } else {
                            label
                        };
                        if ui.button(text).small().ghost().aria_label(label).clicked() {
                            self.edited_git |= self.edit_git;
                            self.edit_git = !self.edit_git;
                        }
                    });
                }
                ui.text("").w(24);
            });
        let needle = self.filter.trim().to_lowercase();
        let order: Vec<_> = if needle.is_empty() {
            Vec::new()
        } else {
            g.rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.key.to_lowercase().contains(&needle).then_some(i))
                .collect()
        };
        let count = if needle.is_empty() {
            g.rows.len()
        } else {
            order.len()
        };
        let mut appended = false;
        let mut remove = None;
        let scope = g.fixed.as_deref().unwrap_or("env:");
        // 环境草稿中的专属地址只覆盖当前集合的通用 baseUrl。
        let service_url = manifest.and_then(|_| {
            let c = hover.collection()?;
            let key = format!("baseUrl.{}", c.id);
            let storage = g.active_storage(&key)?;
            Some((
                translated!("服务地址 · {}", "Service URL · {}", c.name),
                Some(storage),
            ))
        });
        ui.key(("vars", &self.filter), |ui| {
            let list = ui.list(count + 1).fill().estimated_row_height(38);
            list.show(|ui, row| {
                let mut blank = Row {
                    enabled: true,
                    ..Default::default()
                };
                let idx = if needle.is_empty() {
                    (row < count).then_some(row)
                } else {
                    order.get(row).copied()
                };
                let r = match idx {
                    Some(i) => &mut g.rows[i],
                    None => &mut blank,
                };
                let mut changed = false;
                let key = r.key.trim();
                let covered = if r.enabled && !key.is_empty() {
                    hover.overridden_by(scope, key).or_else(|| {
                        if key == "baseUrl" {
                            service_url.clone()
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                let effective = r.enabled && covered.is_none();
                ui.column().w_fill().children(|ui| {
                    ui.row()
                        .h(37)
                        .w_fill()
                        .items_center()
                        .px(6)
                        .gap(6)
                        .children(|ui| {
                            if !r.enabled {
                                ui.text(tr("已停用")).text_sm().muted();
                            }
                            let locked = r.shared_key && !self.edit_git;
                            if let Some(c) = r
                                .key
                                .strip_prefix("baseUrl.")
                                .and_then(|id| manifest?.collection(id))
                            {
                                ui.text(translated!("{} · 地址", "{} · URL", c.name))
                                    .text_sm()
                                    .w_fill()
                                    .truncate();
                            } else {
                                let key = ui
                                    .text_input(&mut r.key)
                                    .unframed()
                                    .small()
                                    .w_fill()
                                    .placeholder(tr("变量名"))
                                    .aria_label(translated!(
                                        "变量名 {}",
                                        "Variable name {}",
                                        row + 1
                                    ));
                                changed |= if locked { key.read_only() } else { key }.changed();
                            }
                            let mask = !self.reveal && secret(&r.key);
                            let local = r.local_active();
                            let active = effective && local;
                            ui.row().w_fill().gap(3).items_center().children(|ui| {
                                check(ui, active, t.success);
                                let edited = hover
                                    .input(
                                        ui,
                                        &mut r.local,
                                        trace::Input::Cell(mask),
                                        translated!("本地值 {}", "Local value {}", row + 1),
                                        if r.empty_override {
                                            tr("空值")
                                        } else {
                                            "—"
                                        },
                                    )
                                    .changed();
                                if edited {
                                    r.empty_override = false;
                                    changed = true;
                                }
                            });
                            if !only_local {
                                let active = effective && !local && !r.shared.is_empty();
                                ui.row().w_fill().gap(3).items_center().children(|ui| {
                                    check(ui, active, git_ink(t));
                                    let label = translated!("Git 值 {}", "Git value {}", row + 1);
                                    let hint = if r.shared_key && r.shared.is_empty() {
                                        tr("仅名称")
                                    } else {
                                        "—"
                                    };
                                    if self.edit_git {
                                        if hover
                                            .input(
                                                ui,
                                                &mut r.shared,
                                                trace::Input::Cell(mask),
                                                label,
                                                hint,
                                            )
                                            .changed()
                                        {
                                            r.shared_key = true;
                                            changed = true;
                                        }
                                    } else {
                                        let text = if r.shared.is_empty() {
                                            hint
                                        } else if mask {
                                            "••••••••"
                                        } else {
                                            &r.shared
                                        };
                                        let cell = ui
                                            .text(text)
                                            .text_sm()
                                            .w_fill()
                                            .truncate()
                                            .tooltip(text);
                                        if !active {
                                            cell.muted();
                                        }
                                    }
                                });
                            }
                            if idx.is_none() {
                                ui.text("").w(24);
                            } else {
                                let menu = ui
                                    .button(translated!(
                                        "变量操作 {}",
                                        "Variable actions {}",
                                        row + 1
                                    ))
                                    .icon(I::More)
                                    .icon_only()
                                    .small()
                                    .ghost()
                                    .tooltip(tr("更多"))
                                    .response();
                                ui.dropdown_menu(&menu).children(|ui| {
                                    if ui
                                        .menu_item(if r.enabled {
                                            tr("在本地停用")
                                        } else {
                                            tr("在本地启用")
                                        })
                                        .clicked()
                                    {
                                        r.enabled = !r.enabled;
                                        changed = true;
                                    }
                                    if local
                                        && r.shared_key
                                        && ui.menu_item(tr("清空本地值")).clicked()
                                    {
                                        r.local.clear();
                                        r.empty_override = false;
                                        changed = true;
                                    }
                                    if self.edit_git && r.shared.is_empty() && !r.key.is_empty() {
                                        let action = if r.shared_key {
                                            tr("移除 Git 变量名")
                                        } else {
                                            tr("仅将名称保存到 Git")
                                        };
                                        if ui.menu_item(action).clicked() {
                                            r.shared_key = !r.shared_key;
                                            changed = true;
                                        }
                                    }
                                    if !locked
                                        && ui
                                            .menu_item(if r.shared_key {
                                                tr("删除整行（含 Git）")
                                            } else {
                                                tr("删除变量")
                                            })
                                            .clicked()
                                    {
                                        remove = idx;
                                    }
                                });
                            }
                        });
                    if let Some((source, storage)) = covered {
                        override_note(ui, &source, storage);
                    } else if r.enabled && r.local_active() && !r.shared.is_empty() {
                        ui.row()
                            .w_fill()
                            .h(23)
                            .pb(5)
                            .px(6)
                            .gap(5)
                            .items_center()
                            .children(|ui| {
                                ui.icon(I::Monitor).size(13).text_color(t.success);
                                ui.text(tr("Git 值已被本地值覆盖")).text_sm().muted();
                            });
                    }
                    line(ui);
                });
                if changed {
                    dirty = true;
                    if idx.is_none() {
                        g.rows.push(blank);
                        appended = true;
                    }
                }
            });
        });
        if appended {
            self.filter.clear();
        }
        if let Some(n) = remove {
            g.rows.remove(n);
            dirty = true;
        }
        if !only_local {
            ui.row()
                .w_fill()
                .h(20)
                .items_center()
                .gap(5)
                .children(|ui| {
                    ui.icon(if self.edit_git {
                        I::GitBranch
                    } else {
                        I::Check
                    })
                    .size(14)
                    .text_color(if self.edit_git {
                        blue(t)
                    } else {
                        t.success
                    });
                    ui.text(if self.edit_git {
                        tr("Git 值明文写入项目文件，请勿填写密钥")
                    } else {
                        tr("本地优先，留空使用 Git。勾号表示当前生效的值。")
                    })
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate();
                });
        }
        dirty
    }
}

pub(super) fn override_badge(ui: &mut Ui<'_>) {
    let t = ui.theme();
    ui.row()
        .h(21)
        .px(6)
        .gap(4)
        .items_center()
        .rounded(5)
        .bg(t.surface.mix(t.warning, 0.10))
        .children(|ui| {
            ui.icon(I::Layers).size(13).text_color(t.warning);
            ui.text(tr("已被覆盖"))
                .text_sm()
                .font_medium()
                .text_color(t.warning);
        });
}

fn override_note(ui: &mut Ui<'_>, source: &str, storage: Option<Storage>) {
    ui.row()
        .w_fill()
        .h(28)
        .pb(7)
        .px(6)
        .gap(7)
        .items_center()
        .children(|ui| {
            override_badge(ui);
            if let Some(storage) = storage {
                badge(ui, storage);
            }
            ui.text(source)
                .text_sm()
                .w_fill()
                .truncate()
                .tooltip(source);
        });
}

fn check(ui: &mut Ui<'_>, active: bool, ink: cpui::Color) {
    if active {
        ui.icon(I::Check).size(14).text_color(ink);
    } else {
        ui.text("").w(14);
    }
}

pub(super) struct Scoped {
    group: Group,
    initial: LocalValues,
    pub table: Table,
}

impl Scoped {
    pub fn new(scope: &str, shared: &Vars, local: &LocalValues) -> Self {
        Self {
            group: Group::read(tr("变量"), scope, shared, local),
            initial: local.clone(),
            table: Table::default(),
        }
    }
    pub fn locate(&mut self, key: &str, create: bool) {
        self.table.filter = key.into();
        if create {
            self.group.insert(key);
        }
    }
    pub fn paint(&mut self, ui: &mut Ui<'_>, hover: &mut trace::Hover) {
        self.table.paint(ui, &mut self.group, hover, None);
    }
    pub fn service_override(&self, ui: &mut Ui<'_>, hover: &trace::Hover) -> bool {
        let scope = self.group.fixed.as_deref().unwrap();
        if let Some((source, storage)) = hover.overridden_by(scope, "baseUrl") {
            override_note(ui, &source, storage);
        } else if let Some(storage) = self.group.active_storage("baseUrl") {
            override_note(ui, "Collection · baseUrl", Some(storage));
        } else {
            return false;
        }
        true
    }
    pub fn values(&self) -> Result<(Vars, LocalValues)> {
        let mut local = self.initial.clone();
        let scope = self.group.fixed.as_deref().unwrap();
        local.values.remove(scope);
        local.disabled.remove(scope);
        local.keychain.remove(scope);
        let vars = self.group.write(scope, &mut local)?;
        Ok((vars, local))
    }
    pub fn update_shared(&mut self, shared: &Vars) -> Result<()> {
        let (previous, local) = self.values()?;
        if previous != *shared {
            if !self.table.edit_git {
                return Err(tr("请先解锁 Git 值").into());
            }
            self.group = Group::read(
                &self.group.name,
                self.group.fixed.as_deref().unwrap(),
                shared,
                &local,
            );
        }
        Ok(())
    }
    pub fn pending(&self, ctx: &Context) -> Result<Option<LocalValues>> {
        let (_, local) = self.values()?;
        if local == self.initial {
            return Ok(None);
        }
        if self.initial != ctx.local {
            return Err(tr("本地值已变化，请重新打开设置").into());
        }
        Ok(Some(local))
    }
}

impl Group {
    fn insert(&mut self, key: &str) -> bool {
        if !key.is_empty() && self.rows.iter().any(|r| r.key == key) {
            return false;
        }
        self.rows.insert(
            0,
            Row {
                key: key.into(),
                enabled: true,
                ..Default::default()
            },
        );
        true
    }
    fn write(&self, id: &str, local: &mut LocalValues) -> Result<Vars> {
        let title = &self.name;
        let mut vars = Vars::new();
        let mut names = BTreeSet::new();
        for row in &self.rows {
            let key = if row.shared_key {
                row.key.as_str()
            } else {
                row.key.trim()
            };
            if key.is_empty() && row.shared.is_empty() && row.local.is_empty() {
                continue;
            }
            if key.trim().is_empty() || key.contains(['{', '}', '\n']) || !names.insert(key) {
                return Err(translated!(
                    "请检查 {title} 的变量名，不能为空或重复",
                    "Check {title} for missing or duplicate variable names"
                ));
            }
            if !row.shared.is_empty() || row.shared_key {
                vars.insert(key.into(), row.shared.clone());
            }
            if !row.local.is_empty() || row.empty_override {
                if row.storage == Storage::Keychain {
                    local
                        .keychain
                        .entry(id.to_owned())
                        .or_default()
                        .insert(key.into());
                }
                local
                    .values
                    .entry(id.to_owned())
                    .or_default()
                    .insert(key.into(), row.local.clone());
            }
            if !row.enabled
                && (vars.contains_key(key) || !row.local.is_empty() || row.empty_override)
            {
                local
                    .disabled
                    .entry(id.to_owned())
                    .or_default()
                    .insert(key.into());
            }
        }

        Ok(vars)
    }
}

pub(super) struct Editor {
    groups: Vec<Group>,
    active: usize,
    table: Table,
    error: String,
    removing: bool,
    initial: LocalValues,
    pub dirty: bool,
}
impl Editor {
    fn new(m: &Manifest, ctx: &Context) -> Self {
        let mut groups = Vec::new();
        let mut active = m.environments.len();
        for (name, vars) in &m.environments {
            if *name == ctx.environment {
                active = groups.len()
            }
            groups.push(Group::read(name, &env_key(name), vars, &ctx.local));
        }
        groups.push(Group::read(tr("无环境"), "env:", &Vars::new(), &ctx.local));
        Self {
            groups,
            active,
            table: Table::default(),
            error: String::new(),
            removing: false,
            initial: ctx.local.clone(),
            dirty: false,
        }
    }
    pub(super) fn locate(&mut self, scope: &str, key: &str, create: bool) {
        let Some(i) = self.groups.iter().position(|g| match &g.fixed {
            Some(id) => id == scope,
            None => env_key(&g.name) == scope,
        }) else {
            return;
        };
        self.pick(i);
        self.table.filter = key.into();
        if create {
            self.dirty |= self.groups[i].insert(key);
        }
    }
    fn pick(&mut self, i: usize) {
        self.active = i;
        self.removing = false;
        self.table = Table::default();
        self.error.clear();
    }
    fn create(&mut self, copy: bool) {
        let mut group = if copy {
            self.groups[self.active].clone()
        } else {
            Group {
                fixed: None,
                name: tr("新环境").into(),
                rows: vec![Row {
                    key: "baseUrl".into(),
                    enabled: true,
                    shared_key: true,
                    ..Default::default()
                }],
            }
        };
        let base = if copy {
            translated!("{} 副本", "{} copy", group.name)
        } else {
            group.name.clone()
        };
        group.name = base.clone();
        let mut i = 2;
        while self.groups.iter().any(|g| g.name == group.name) {
            group.name = format!("{base} {i}");
            i += 1
        }
        self.groups.push(group);
        self.pick(self.groups.len() - 1);
        self.dirty = true;
    }
    fn apply(&self, ws: &mut Workspace, ctx: &mut Context) -> Result<()> {
        if self.initial != ctx.local {
            return Err(tr("运行期间本地变量已改变，请重新打开环境管理").into());
        }
        let mut manifest = ws.manifest.clone();
        let mut local = self.initial.clone();
        // 保留其他分支独有的环境和集合。
        for scope in self
            .groups
            .iter()
            .filter_map(|g| g.fixed.clone())
            .chain(ws.manifest.environments.keys().map(|name| env_key(name)))
        {
            local.values.remove(&scope);
            local.disabled.remove(&scope);
            local.keychain.remove(&scope);
        }
        let mut envs = BTreeMap::new();
        for g in &self.groups {
            let title = g.name.as_str();
            if title.trim().is_empty() || (g.fixed.is_none() && envs.contains_key(title)) {
                return Err(tr("环境名不能为空或重复").into());
            }
            let id = g.fixed.clone().unwrap_or_else(|| env_key(title));
            let vars = g.write(&id, &mut local)?;
            if id != "env:" {
                envs.insert(title.into(), vars);
            }
        }
        manifest.environments = envs;
        if manifest != ws.manifest {
            ws.update_variables(manifest, true)?;
        }
        if self.groups[self.active].fixed.is_none() {
            ctx.environment.clone_from(&self.groups[self.active].name)
        } else {
            ctx.environment.clear()
        }
        ctx.local = local;
        Ok(())
    }
    fn paint(&mut self, ui: &mut Ui<'_>, m: &Manifest, hover: &mut trace::Hover, trace: &mut bool) -> (bool, bool) {
        let t = ui.theme();
        let mut cancel = false;
        let mut save = false;
        let width = if ui.window_size().0 < 870. {
            176.
        } else {
            240.
        };

        let inset = ui.title_bar_insets().left.max(10.);
        let right = ui.title_bar_insets().right;
        let open = ui.animate_with("environments", 1., motion(SIDEBAR_MS));
        ui.row()
            .fill()
            .bg(t.background)
            .gap(MARGIN)
            .p(MARGIN)
            .children(|ui| {
                ui.column()
                    .w(width)
                    .h_fill()
                    .bg(t.surface)
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .translate((open - 1.) * width, 0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(BAR)
                            .pl(inset)
                            .pr(8)
                            .drag_window()
                            .items_center()
                            .children(|ui| {
                                ui.text(tr("环境管理")).font_semibold();
                                ui.spacer();
                                if tool(ui, I::Plus, tr("新建环境")) {
                                    self.create(false)
                                }
                            });
                        line(ui);
                        ui.column().fill().p(8).gap(6).children(|ui| {
                            let mut pick = None;
                            ui.list(self.groups.len())
                                .fill()
                                .row_height(34)
                                .show(|ui, row| {
                                    let i = row;
                                    let on = self.active == i;
                                    let (_, r) = ui
                                        .row()
                                        .fill()
                                        .items_center()
                                        .rounded(6)
                                        .px(10)
                                        .gap(8)
                                        .bg(if on { selected(t) } else { t.surface })
                                        .hover(|s| s.bg(t.muted))
                                        .children_with_response(|ui| {
                                            let c = if on { blue(t) } else { t.foreground };
                                            ui.icon(if self.groups[i].fixed.is_some() {
                                                I::Monitor
                                            } else {
                                                I::Layers
                                            })
                                            .size(15)
                                            .text_color(c);
                                            ui.text(&self.groups[i].name)
                                                .text_color(c)
                                                .w_fill()
                                                .truncate();
                                            ui.text(self.groups[i].rows.len().to_string())
                                                .text_sm()
                                                .muted();
                                        });
                                    if r.clicked() {
                                        pick = Some(i)
                                    }
                                });
                            if let Some(i) = pick {
                                self.pick(i)
                            }
                            line(ui);
                            if ui.button(tr("私密变量")).ghost().icon(I::Key).w_fill().clicked()
                            {
                                ui.open_dialog("workspace-tool");
                            }
                            ui.row().w_fill().h(34).px(6).items_center().children(|ui| {
                                ui.text(tr("变量来源追踪")).text_sm().w_fill().truncate()
                                    .tooltip(tr("高亮变量，悬停查看并复制当前值、查看来源和覆盖顺序"));
                                ui.switch(trace, "").aria_label(tr("变量来源追踪"));
                            });
                            if ui.button(tr("新建环境")).outline().w_fill().icon(I::Plus).clicked() {
                                self.create(false)
                            }
                        });
                    });
                ui.column()
                    .fill()
                    .bg(t.surface)
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .children(|ui| {
                        ui.row()
                            .h(BAR)
                            .w_fill()
                            .pl(12)
                            .pr(right + 12.)
                            .gap(8)
                            .items_center()
                            .drag_window()
                            .children(|ui| {
                                if tool(ui, I::ArrowLeft, tr("返回请求")) {
                                    cancel = true
                                }
                                ui.text(&m.name).muted().truncate();
                                ui.text("/").muted();
                                ui.text(&self.groups[self.active].name)
                                    .font_semibold()
                                    .truncate()
                                    .w_fill();
                                if self.groups[self.active].fixed.is_none() {
                                    if tool(ui, I::Copy, tr("复制环境")) {
                                        self.create(true)
                                    }
                                    if self.removing {
                                        if ui.button(tr("确认删除环境")).danger().small().clicked()
                                        {
                                            self.groups.remove(self.active);
                                            let local = self
                                                .groups
                                                .iter()
                                                .position(|g| g.fixed.as_deref() == Some("env:"))
                                                .unwrap_or(0);
                                            self.pick(local);
                                            self.dirty = true
                                        }
                                    } else if tool(ui, I::Trash, tr("删除环境")) {
                                        self.removing = true
                                    }
                                }
                            });
                        line(ui);
                        ui.column().fill().p(16).gap(12).children(|ui| {
                            let i = self.active;
                            let g = &mut self.groups[i];
                            if g.fixed.is_none() {
                                ui.row()
                                    .h(34)
                                    .w_fill()
                                    .gap(10)
                                    .items_center()
                                    .children(|ui| {
                                        ui.text(tr("环境名称")).muted();
                                        badge(ui, Storage::Shared);
                                        self.dirty |= ui
                                            .text_input(&mut g.name)
                                            .aria_label(tr("环境名称"))
                                            .w_fill()
                                            .changed();
                                        let b = ui
                                            .button(tr("服务地址"))
                                            .icon(I::Globe)
                                            .icon_end(I::ChevronDown)
                                            .small()
                                            .response();
                                        ui.dropdown_menu(&b).children(|ui| {
                                            for c in &m.services {
                                                if ui.menu_item(&c.name).clicked() {
                                                    let key = format!("baseUrl.{}", c.id);
                                                    self.dirty |= g.insert(&key);
                                                    self.table.filter.clear();
                                                }
                                            }
                                        });
                                    });
                            }
                            self.dirty |= ui.key(("environment", i), |ui| {
                                self.table.paint(ui, g, hover, Some(m))
                            });
                            if !self.error.is_empty() {
                                ui.text(notice(&self.error))
                                    .text_color(t.danger)
                                    .w_fill()
                                    .truncate();
                            }
                            line(ui);
                            ui.row()
                                .h(32)
                                .w_fill()
                                .gap(8)
                                .items_center()
                                .children(|ui| {
                                    ui.spacer();
                                    cancel |= ui.button(tr("取消")).ghost().clicked();
                                    save = ui.button(tr("保存并切换")).primary().clicked();
                                });
                        });
                    });
            });
        (cancel, save)
    }
}

impl Desk {
    pub(super) fn environments(&mut self) {
        if self.vault.loading || self.vault.unavailable {
            self.message = tr("请先完成本机变量加载").into();
            return;
        }
        self.variables = Some(Editor::new(&self.ws.manifest, &self.ctx));
    }
    pub(super) fn variables_view(&mut self, ui: &mut Ui<'_>) {
        let Some(mut ed) = self.variables.take() else {
            return;
        };
        let mut hover = trace::Hover::new(
            &self.ws,
            &self.ctx,
            &self.vault,
            &mut self.completion,
            self.preferences.trace,
            &self.pages[self.active].item,
        );
        let (cancel, save) = ed.paint(ui, &self.ws.manifest, &mut hover, &mut self.preferences.trace);
        hover.show(ui, false);
        if self.tool.is_some() || ui.is_dialog_open("workspace-tool") {
            self.tool.get_or_insert_with(|| Box::new(tools::Dialog::Vault(Default::default())));
            self.tool_dialog(ui);
            self.variables = Some(ed);
            return;
        }
        if cancel || !ed.dirty && ui.key_pressed(Key::Escape) {
            return;
        }
        if save {
            match self
                .writable()
                .and_then(|_| ed.apply(&mut self.ws, &mut self.ctx))
            {
                Ok(()) => {
                    self.sessions.clear_removed_cookies(&self.ws.manifest);
                    if self.ctx.local != ed.initial {
                        self.vault.save(&self.ctx.local)
                    }
                    self.saved_dirty = true;
                    self.message = tr("变量已应用").into();
                    return;
                }
                Err(e) => ed.error = e,
            }
        }
        self.variables = Some(ed);
    }
}

#[cfg(test)]
#[test]
fn project_variables_legacy_keychain_and_move() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::create(&dir.path().join("demo"), "演示").unwrap();
    let mut old = LocalValues::default();
    old.values.insert(
        String::new(),
        Vars::from([("token".into(), "only-in-keychain".into())]),
    );
    save_local(&ws.local_key(), &old).unwrap();
    atomic(&dir.path().join(format!("local-{}", ws.local_key())), "1").unwrap();
    let mut store = Store::new(&ws, dir.path());
    let mut ctx = Context {
        local: store.load(load_local).unwrap(),
        ..Default::default()
    };
    let mut ed = Scoped::new("", &ws.manifest.variables, &ctx.local);
    assert!(ed.group.rows[0].storage == Storage::Keychain);
    ed.group.rows.push(Row {
        key: "password".into(),
        local: "disk-only".into(),
        enabled: true,
        ..Default::default()
    });
    ed.group.rows.push(Row {
        key: "apiKey".into(),
        shared: "explicit-shared".into(),
        enabled: true,
        ..Default::default()
    });
    let mut manifest = ws.manifest.clone();
    (manifest.variables, ctx.local) = ed.values().unwrap();
    ws.update_variables(manifest, true).unwrap();
    store.save(ctx.local.clone(), save_local).unwrap();
    let path = ws
        .root
        .join(".wingapi-local")
        .join(format!("{}.json", ws.manifest.id));
    let raw = read_text(&path).unwrap();
    assert!(raw.contains("disk-only") && !raw.contains("only-in-keychain"));
    let shared = read_text(&ws.root.join("wingapi.yaml")).unwrap();
    assert!(
        shared.contains("explicit-shared")
            && !shared.contains("only-in-keychain")
            && !shared.contains("disk-only")
    );
    ctx.local = store.load(load_local).unwrap();
    assert_eq!(ctx.local.values[""]["token"], "only-in-keychain");
    assert!(ctx.local.keychain[""].contains("token"));
    let mut ed = Scoped::new("", &ws.manifest.variables, &ctx.local);
    for r in &mut ed.group.rows {
        if r.key == "token" {
            r.storage = Storage::Project
        }
        if r.key == "password" {
            r.storage = Storage::Keychain;
            r.enabled = false;
        }
    }
    let mut manifest = ws.manifest.clone();
    (manifest.variables, ctx.local) = ed.values().unwrap();
    ws.update_variables(manifest, true).unwrap();
    store.save(ctx.local, save_local).unwrap();
    let raw = read_text(&path).unwrap();
    assert!(raw.contains("only-in-keychain") && !raw.contains("disk-only"));
    let saved = load_local(&ws.local_key()).unwrap();
    assert_eq!(saved.values[""]["password"], "disk-only");
    assert!(!saved.values[""].contains_key("token"));
    let again = Store::new(&ws, dir.path()).load(load_local).unwrap();
    assert!(again.disabled[""].contains("password"));
}
