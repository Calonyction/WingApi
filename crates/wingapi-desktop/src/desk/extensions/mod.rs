//! 抓包按需启用。
mod capture;
use super::*;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum CaptureView {
    #[default]
    Closed,
    Background,
    Tab,
    Split,
}

#[derive(Default)]
pub(super) struct Extensions {
    pub managing: bool,
    capture: Option<Box<capture::Panel>>,
    pub capture_view: CaptureView,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Enabled {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capture: bool,
}

const DESC: &str = "记录和对比 HTTP 请求，导入 HAR，转为用例或 Mock";

pub(super) fn matches_setting(query: &str) -> bool {
    shortcuts::matches_name("抓包", query) || shortcuts::matches_name(DESC, query)
}

impl Extensions {
    pub fn active(&self) -> bool {
        self.capturing()
    }
    pub fn enter(&mut self, enabled: Enabled) {
        if enabled.capture {
            self.show_capture()
        } else {
            self.managing = true
        }
    }
    pub fn disable(&mut self, enabled: Enabled) {
        if !enabled.capture {
            if let Some(log) = self.recording() {
                log.stop_writers();
            }
            self.capture = None;
            self.capture_view = CaptureView::Closed;
        }
    }
    pub fn manage(&mut self, ui: &mut Ui<'_>, enabled: &mut Enabled, filter: &str) -> bool {
        let mut close = false;
        ui.text(translated!(
            "适用于本机所有项目。关闭扩展会停止正在运行的任务。",
            "Applies to all local projects. Disabling an extension stops its running tasks."
        ))
        .text_sm()
        .muted()
        .w_fill();
        let query = filter.trim().to_ascii_lowercase();
        let all = shortcuts::matches_name("扩展", &query);
        preferences::group(ui, "", |ui| {
            if all || matches_setting(&query) {
                let (name, desc, on) = ("抓包", DESC, &mut enabled.capture);
                ui.row()
                    .w_fill()
                    .h(54)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.column().w_fill().gap(3).children(|ui| {
                            ui.text(tr(name)).font_medium();
                            ui.text(tr(desc))
                                .text_sm()
                                .muted()
                                .w_fill()
                                .truncate()
                                .tooltip(tr(desc));
                        });
                        if ui
                            .button(translated!("打开", "Open"))
                            .small()
                            .ghost()
                            .aria_label(translated!("打开{}", "Open {}", tr(name)))
                            .disabled(!*on)
                            .clicked()
                        {
                            self.show_capture();
                            close = true;
                        }
                        ui.switch(on, "")
                            .aria_label(translated!("启用{}", "Enable {}", tr(name)));
                    });
            }
        });
        close
    }
}
