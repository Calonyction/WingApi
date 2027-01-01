//! WingApi 桌面入口和独立的本机验证区。
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#[macro_use]
mod language;
mod desk;
mod model;
mod panels;
mod session;
mod shell;
#[cfg(test)]
mod tests;
mod theme;

use cpui::{App, Key, Options, Shortcut, Ui};
use model::Project;
use session::Session;
use theme::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum View {
    #[default]
    Files,
    Search,
    Recent,
}

struct Studio {
    back: bool,
    projects: [Project; 2],
    project: usize,
    side: bool,
    view: View,
    focus_search: bool,
    vertical: bool,
    split: [f32; 2],
    session: Option<Session>,
    restore: Option<(usize, Option<usize>)>,
    samples: Result<Vec<wingapi_domain::Operation>, String>,
    composing: bool,
}

impl Studio {
    fn new(mut session: Option<Session>) -> Self {
        let restore = session.as_mut().and_then(|s| s.previous.take());
        Self {
            back: false,
            projects: [Project::new(true), Project::new(false)],
            project: 0,
            side: true,
            view: View::Files,
            focus_search: false,
            vertical: false,
            split: [402., 260.],
            session,
            restore,
            samples: wingapi_app::verify(),
            composing: false,
        }
    }

    fn search(&mut self) {
        self.side = true;
        self.view = View::Search;
        self.focus_search = true;
    }

    fn hotkeys(&mut self, ui: &mut Ui<'_>) {
        let preedit = !ui.input().preedit.is_empty();
        let busy = preedit || self.composing;
        self.composing = preedit;
        if busy || ui.is_dialog_open("samples") || ui.is_dialog_open("restore") {
            return;
        }
        if ui.shortcut_pressed(Shortcut::command('b')) {
            self.side = !self.side;
        }
        if ui.shortcut_pressed(Shortcut::command('k'))
            || ui.shortcut_pressed(Shortcut::command('p'))
        {
            self.search();
        }
        if ui.shortcut_pressed(Shortcut::command('t')) {
            self.projects[self.project].scratch();
        }
        if ui.key_pressed(Key::Escape) && self.view == View::Search {
            self.view = View::Files;
            ui.clear_focus();
        }
        let p = &mut self.projects[self.project];
        if ui.shortcut_pressed(Shortcut::command('w'))
            && let Some(id) = p.active
        {
            p.close(id);
        }
        // 编辑框会认领普通回车，带主修饰键的回车单独处理；提交候选词的同帧不发送。
        if ui
            .input()
            .shortcuts
            .contains(&Shortcut::command(Key::Enter))
            && ui.input().text.is_empty()
        {
            ui.take_key(Key::Enter);
            p.run_active(ui.waker());
        }
    }
}

impl App for Studio {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        for project in &mut self.projects {
            for doc in &mut project.docs {
                doc.poll();
            }
        }
        if self.restore.is_some()
            && !ui.is_dialog_open("restore")
            && !ui.dialog_dismissed("restore")
        {
            ui.open_dialog("restore");
        }
        self.hotkeys(ui);
        let shown = ui.animate_with(
            "sidebar",
            if self.side { 1. } else { 0. },
            motion(SIDEBAR_MS),
        );
        let visible = (SIDE * shown).round();
        let t = ui.theme();
        ui.column().fill().bg(t.background).children(|ui| {
            ui.row()
                .fill()
                .px(MARGIN)
                .pt(MARGIN)
                .gap(MARGIN * shown)
                .children(|ui| {
                    if visible > 0. {
                        ui.column()
                            .w(visible)
                            .h_fill()
                            .overflow_hidden()
                            .translate(visible - SIDE, 0)
                            .children(|ui| {
                                ui.column()
                                    .w(SIDE)
                                    .h_fill()
                                    .bg(t.surface)
                                    .rounded(RADIUS)
                                    .overflow_hidden()
                                    .children(|ui| self.sidebar(ui));
                            });
                    }
                    ui.key("workbench", |ui| {
                        ui.column()
                            .fill()
                            .bg(t.surface)
                            .rounded(RADIUS)
                            .overflow_hidden()
                            .children(|ui| {
                                self.tabs(ui, visible);
                                let index = self.project;
                                if let Some(id) = self.projects[index].active {
                                    let narrow = ui.window_size().0 - visible < 694.;
                                    let vertical = self.vertical || narrow;
                                    ui.key((index, id), |ui| {
                                        self.request_bar(ui, id, narrow);
                                        let doc = &mut self.projects[index].docs[id];
                                        let area = ui.resizable(&mut self.split[vertical as usize]);
                                        let area = if vertical {
                                            area.vertical().min(148).min_rest(144)
                                        } else {
                                            area.min(300).min_rest(320)
                                        };
                                        area.first(|ui| panels::request(ui, doc))
                                            .second(|ui| panels::response(ui, doc));
                                    });
                                } else {
                                    self.empty(ui)
                                }
                            });
                    });
                });
            self.status(ui);
        });
        self.dialogs(ui);
        if let Some(session) = &mut self.session
            && self.restore.is_none()
        {
            let p = &self.projects[self.project];
            if let Err(e) = session.remember(self.project, p.active.filter(|d| *d < p.builtins)) {
                eprintln!("无法保存工作区位置：{e}");
                self.session = None;
            }
        }
    }
}

fn main() -> Result<(), cpui::Error> {
    wingapi_app::scripts::worker_entry();
    let options = Options::new("WingApi")
        .size(1190, 762)
        .min_size(730, 540)
        .centered()
        .pause_loading_when_unfocused(true)
        .integrated_title_bar(true);
    let session = Session::directory().and_then(|d| Session::open(&d).ok());
    let desktop = desk::Desktop::new(Studio::new(session));
    cpui::run(desktop.options(options), desktop)
}
