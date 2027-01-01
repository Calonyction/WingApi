//! 只保留当前标签最近一次运行的结果。未搜索时直接按可见行访问原始列表。
use super::*;

#[derive(Default)]
pub(in crate::desk) struct Console {
    lines: Vec<String>,
    query: String,
    matches: Vec<usize>,
}

impl Console {
    pub(in crate::desk) fn new(lines: Vec<String>) -> Option<Box<Self>> {
        (!lines.is_empty()).then(|| {
            Box::new(Self {
                lines,
                ..Default::default()
            })
        })
    }

    pub(in crate::desk) fn append(&mut self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.lines.extend(lines);
            self.query.clear();
        }
    }

    fn filter(&mut self, query: &str) {
        if self.query == query {
            return;
        }
        self.query.clear();
        self.query.push_str(query);
        self.matches.clear();
        if !query.is_empty() {
            self.matches.extend(
                self.lines
                    .iter()
                    .enumerate()
                    .filter_map(|(i, line)| line.contains(query).then_some(i)),
            );
        }
    }
}

pub(super) fn show(ui: &mut Ui<'_>, p: &mut Page, focus: bool) -> bool {
    let Some(console) = &mut p.console else {
        ui.column().fill().center().children(|ui| {
            ui.text(tr("发送后在这里查看脚本日志和操作结果"))
                .text_sm()
                .muted();
        });
        return false;
    };
    let mut focused = false;
    let mut clear = false;
    ui.row().w_fill().items_center().gap(4).children(|ui| {
        focused = response_search(ui, &mut p.find, focus);
        console.filter(&p.find);
        if tool(ui, I::Copy, tr("复制控制台内容")) {
            let text = if console.query.is_empty() {
                console.lines.join("\n")
            } else {
                console
                    .matches
                    .iter()
                    .map(|&i| console.lines[i].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            ui.copy_text(text);
        }
        clear = tool(ui, I::Trash, tr("清空控制台"));
    });
    if clear {
        p.console = None;
        p.find.clear();
        return false;
    }
    let filtered = !console.query.is_empty();
    let count = if filtered {
        console.matches.len()
    } else {
        console.lines.len()
    };
    if count == 0 {
        ui.text(tr("无匹配内容")).muted();
    }
    let t = ui.theme();
    ui.list(count).row_height(28).fill().show(|ui, i| {
        let line = &console.lines[if filtered { console.matches[i] } else { i }];
        let color = match line.split_once("  ").map(|(kind, _)| kind) {
            Some("通过") => t.success,
            Some("失败" | "ERROR") => t.danger,
            Some("WARN") => t.warning,
            Some("INFO") => blue(t),
            Some("LOG") => t.foreground,
            _ => t.muted_foreground,
        };
        let text = notice(line);
        ui.text(text.as_ref())
            .mono()
            .text_sm()
            .text_color(color)
            .w_fill()
            .truncate()
            .selectable()
            .tooltip(text.as_ref());
    });
    focused
}
