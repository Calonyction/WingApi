//! 菜单项只传回命令编号。下一帧按当前界面状态校验，再走原有命令处理。
use super::*;
use commands::Action::Form;
use commands::{Action, Action::*, TabRange};
use cpui::KeyCode;
use objc2::{MainThreadMarker, MainThreadOnly, extern_class, extern_methods, runtime::NSObject};
use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::{CString, c_char};

extern_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct WingApiAppMenu;
);
impl WingApiAppMenu {
    extern_methods!(
        #[unsafe(method(controlHeld))]
        fn control_held(mtm: MainThreadMarker) -> bool;
        #[unsafe(method(openTerminal:))]
        fn open_terminal(path: *const c_char, mtm: MainThreadMarker) -> bool;
        #[unsafe(method(installForEnglish:handler:))]
        fn install(english: bool, handler: extern "C" fn(usize), mtm: MainThreadMarker) -> bool;
        #[unsafe(method(item:section:title:key:modifiers:state:))]
        fn item(
            index: usize,
            section: u8,
            title: *const c_char,
            key: u16,
            modifiers: u8,
            state: u8,
            mtm: MainThreadMarker,
        );
        #[unsafe(method(finishForEnglish:))]
        fn finish(english: bool, mtm: MainThreadMarker);
        #[unsafe(method(recent:title:))]
        fn recent(index: usize, title: *const c_char, mtm: MainThreadMarker);
    );
}

pub(super) fn control_held() -> bool {
    MainThreadMarker::new().is_some_and(WingApiAppMenu::control_held)
}

pub(super) fn open_terminal(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else { return false };
    MainThreadMarker::new().is_some_and(|mtm| WingApiAppMenu::open_terminal(path.as_ptr(), mtm))
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
    static WAKE: OnceCell<Waker> = const { OnceCell::new() };
    static REQUESTED: Cell<Option<usize>> = const { Cell::new(None) };
}

extern "C" fn request(index: usize) {
    REQUESTED.set(Some(index));
    WAKE.with(|wake| {
        if let Some(waker) = wake.get() {
            waker.wake();
        }
    });
}

fn equivalent(key: Shortcut) -> (u16, u8) {
    let code = match key.key {
        KeyCode::Char(c) => c as u16,
        KeyCode::Named(Key::Enter) => 13,
        KeyCode::Named(Key::Tab) => 9,
        KeyCode::Named(Key::Up) => 0xf700,
        KeyCode::Named(Key::Down) => 0xf701,
        KeyCode::Named(Key::Left) => 0xf702,
        KeyCode::Named(Key::Right) => 0xf703,
        KeyCode::Named(k) if k >= Key::F1 && k <= Key::F12 => 0xf704 + k as u16 - Key::F1 as u16,
        _ => return (0, 0),
    };
    let m = key.mods;
    (
        code,
        (m.cmd as u8) | (m.ctrl as u8) << 1 | (m.alt as u8) << 2 | (m.shift as u8) << 3,
    )
}

// 分组编号对应 AppKit 的菜单和分隔线。快捷键始终取自用户的当前绑定。
const ITEMS: &[(u8, Action, &str, &str)] = &[
    (0, Settings, "设置…", "Settings…"),
    (1, New, "新建请求", "New Request"),
    (1, Form(Popup::NewProject), "新建项目…", "New Project…"),
    (1, Open, "打开项目…", "Open Project…"),
    (2, RecentProjects, "最近项目…", "Recent Projects…"),
    (3, Form(Popup::Import), "导入…", "Import…"),
    (4, Form(Popup::Save), "保存", "Save"),
    (
        4,
        Form(Popup::SaveCase),
        "另存为用例…",
        "Save as Test Case…",
    ),
    (5, Close, "关闭标签页", "Close Tab"),
    (
        5,
        CloseTabs(TabRange::All),
        "关闭所有标签页",
        "Close All Tabs",
    ),
    (6, Find, "查找…", "Find…"),
    (7, Commands, "命令面板…", "Command Palette…"),
    (7, Search, "搜索接口…", "Search Requests…"),
    (8, Sidebar, "隐藏侧边栏", "Hide Sidebar"),
    (9, Layout(false), "左右分屏", "Side by Side"),
    (9, Layout(true), "上下分屏", "Stacked"),
    (10, Tab(false), "上一个标签页", "Previous Tab"),
    (10, Tab(true), "下一个标签页", "Next Tab"),
    (10, Reopen, "重新打开已关闭标签页", "Reopen Closed Tab"),
];
const SHORTCUTS: usize = ITEMS.len();
const FIRST_PROJECT: usize = SHORTCUTS + 1;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Workspace,
    Only(Action),
    Disabled,
}

#[derive(Clone, Copy, PartialEq)]
struct ItemState {
    title: &'static str,
    key: Option<Shortcut>,
    enabled: bool,
    checked: bool,
}

struct Menu {
    english: bool,
    root: PathBuf,
    projects: Vec<commands::RecentProject>,
    items: [Option<ItemState>; FIRST_PROJECT],
}

impl Desk {
    fn menu_enabled(&self, scope: Scope, action: Action) -> bool {
        if scope != Scope::Workspace {
            return scope == Scope::Only(action)
                && (action != Form(Popup::Save) || self.writable().is_ok());
        }
        let capture =
            self.extensions.capture_view == extensions::CaptureView::Tab && !self.git.active;
        match action {
            Reopen => !self.closed.is_empty(),
            Close => {
                self.git.active || capture || !self.state.pins.contains(&self.current().item.id)
            }
            CloseTabs(range) => !capture && self.tabs_to_close(self.active, range).next().is_some(),
            Tab(_) => {
                self.pages.len() > 1
                    || self.extensions.capture_view != extensions::CaptureView::Closed
            }
            Form(Popup::Save | Popup::SaveCase) => {
                !capture && !self.git.active && !self.git.full && self.writable().is_ok()
            }
            Form(Popup::Import) => self.writable().is_ok(),
            Layout(_) => {
                !capture && !self.git.active && !self.git.full && self.current().panel != docs::TAB
            }
            Sidebar => !self.git.full,
            Find => self.git.focus != shortcuts::Scope::Message,
            _ => true,
        }
    }

    pub(super) fn menu_action(&mut self, ui: &mut Ui<'_>, scope: Scope) -> Option<Action> {
        let mtm = MainThreadMarker::new()?;
        let en = english();
        let index = REQUESTED.take();
        if index.is_some() {
            ui.request_repaint();
        }
        let mut project = None;
        let mut selected = None;
        MENU.with_borrow_mut(|cache| {
            if cache
                .as_ref()
                .is_none_or(|m| m.english != en || m.root != self.ws.root)
            {
                if !WingApiAppMenu::install(en, request, mtm) {
                    return;
                }
                WAKE.with(|wake| {
                    wake.get_or_init(|| ui.waker());
                });
                *cache = Some(Menu {
                    english: en,
                    root: self.ws.root.clone(),
                    projects: self.other_projects(),
                    items: [None; FIRST_PROJECT],
                });
            }
            let menu = cache.as_mut().unwrap();
            let installing = menu.items[0].is_none();
            let width = ui.window_size().0
                - 2. * MARGIN
                - if self.side {
                    self.preferences.sidebar_width + preferences::SIDEBAR_DIVIDER
                } else {
                    0.
                };
            let vertical = self.preferences.vertical || width < MIN_SIDE_BY_SIDE;
            let help = (11, Settings, "键盘快捷键", "Keyboard Shortcuts");
            for (i, &(section, action, zh, english)) in ITEMS.iter().chain([&help]).enumerate() {
                let (zh, english) = match action {
                    Sidebar if !self.side => ("显示侧边栏", "Show Sidebar"),
                    Close if self.git.active => ("关闭差异", "Close Diff"),
                    _ => (zh, english),
                };
                let item = ItemState {
                    title: if en { english } else { zh },
                    key: if i == SHORTCUTS {
                        None
                    } else {
                        self.shortcuts.key(action)
                    },
                    enabled: self.menu_enabled(scope, action),
                    checked: action == Layout(vertical),
                };
                if index == Some(i) && item.enabled {
                    selected = Some(action);
                }
                if menu.items[i] == Some(item) {
                    continue;
                }
                let (key, modifiers) = item.key.map_or((0, 0), equivalent);
                let title = CString::new(item.title).unwrap();
                WingApiAppMenu::item(
                    i,
                    section,
                    title.as_ptr(),
                    key,
                    modifiers,
                    u8::from(item.enabled) | (u8::from(item.checked) << 1),
                    mtm,
                );
                if action == RecentProjects && menu.items[i].is_none() {
                    for (n, p) in menu.projects.iter().take(3).enumerate() {
                        let name = if p.needs_path(&self.ws, &menu.projects) {
                            format!("{} — {}", p.name, p.path)
                        } else {
                            p.name.clone()
                        };
                        if let Ok(name) = CString::new(name) {
                            WingApiAppMenu::recent(FIRST_PROJECT + n, name.as_ptr(), mtm);
                        }
                    }
                }
                menu.items[i] = Some(item);
            }
            if installing {
                WingApiAppMenu::finish(en, mtm);
            }
            if scope == Scope::Workspace
                && let Some(n) = index.and_then(|i| i.checked_sub(FIRST_PROJECT))
            {
                project = menu.projects.get(n).map(|p| p.path.clone());
            }
        });
        if let Some(path) = project {
            let result = self.switch(Path::new(&path), None);
            self.report(result);
        }
        if index == Some(SHORTCUTS) && selected == Some(Settings) {
            self.open_shortcuts(ui);
            return None;
        }
        selected
    }
}

#[test]
fn menu_respects_shortcuts_and_workspace_state() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::create(&dir.path().join("project"), "菜单测试").unwrap();
    std::fs::write(
        dir.path().join("shortcuts.json"),
        r#"{"new":"mod-u","open-project":""}"#,
    )
    .unwrap();
    let mut desk = Desk::load(ws, dir.path().into());
    for &(_, cmd, _, _) in ITEMS {
        assert!(commands::COMMANDS.iter().any(|row| row.3 == cmd));
        assert!(!desk.menu_enabled(Scope::Disabled, cmd));
        assert_eq!(desk.menu_enabled(Scope::Only(Find), cmd), cmd == Find);
    }
    assert_eq!(
        equivalent(desk.shortcuts.key(New).unwrap()),
        ('u' as u16, 1)
    );
    assert!(desk.shortcuts.key(Open).is_none());
    assert!(!desk.menu_enabled(Scope::Workspace, Reopen));
    assert!(!desk.menu_enabled(Scope::Workspace, Tab(true)));
    assert!(desk.menu_enabled(Scope::Workspace, Close));
    desk.state.pins.insert(desk.current().item.id.clone());
    assert!(!desk.menu_enabled(Scope::Workspace, Close));
    assert!(!desk.menu_enabled(Scope::Workspace, CloseTabs(TabRange::All)));
    desk.state.pins.clear();
    desk.close(0);
    assert!(desk.menu_enabled(Scope::Workspace, Reopen));
    desk.extensions.capture_view = extensions::CaptureView::Tab;
    assert!(!desk.menu_enabled(Scope::Workspace, Form(Popup::Save)));
    assert!(desk.menu_enabled(Scope::Workspace, Tab(false)));
}
