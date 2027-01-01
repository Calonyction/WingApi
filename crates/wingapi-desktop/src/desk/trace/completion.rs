//! 所有模板编辑器共用光标处的补全列表，键盘焦点留在原输入框。
use super::*;
use std::ops::Range;

#[derive(Default)]
pub(in crate::desk) struct Completion {
    active: Option<Control>,
    previous: Option<cpui::Id>,
    bounds: Rect,
    selected: usize,
    key: Option<Key>,
    has_matches: bool,
}

impl Completion {
    pub(super) fn open(&self) -> bool {
        self.active.is_some()
    }

    // 在快捷键、对话框和多行输入框处理按键前，只接管上一帧仍有焦点的补全列表。
    pub(in crate::desk) fn keys(&mut self, ui: &mut Ui<'_>, composing: bool) -> bool {
        let input = self.active.take();
        self.previous = input.map(|r| r.id());
        self.key = None;
        let Some(input) = input else { return false };
        if composing || !ui.input().text.is_empty() || ui.input().shift || ui.input().command {
            return false;
        }
        for key in [Key::Escape, Key::Up, Key::Down, Key::Enter] {
            if (key == Key::Escape || self.has_matches)
                && ui.key_pressed_on(&input, key)
                && !ui
                    .input()
                    .shortcuts
                    .iter()
                    .any(|s| s.key == cpui::KeyCode::Named(key) && s.mods != cpui::Mods::default())
                && ui.take_key(key)
            {
                self.key = Some(key);
                return key == Key::Enter;
            }
        }
        false
    }
}

fn target(text: &str, caret: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..caret)?;
    let start = before.rfind("{{")?;
    let query = &before[start + 2..];
    if query.contains(['{', '}', '\n', '\r']) {
        return None;
    }
    // 编辑已有占位符时替换整个名字和闭合括号，保留后面的路径及正文。
    let tail = &text[caret..];
    let end = if tail.starts_with('}') && before[..start].trim_end().ends_with(':') {
        // 未加引号的 JSON 值可能紧挨对象结尾，只替换多出来的右括号。
        let extra = before[..start]
            .bytes()
            .chain(tail.bytes())
            .fold(0isize, |n, c| match c {
                b'{' => n - 1,
                b'}' => n + 1,
                _ => n,
            });
        caret + (extra.clamp(0, 2) as usize).min(tail.bytes().take_while(|&c| c == b'}').count())
    } else if let Some((suffix, _)) = tail.split_once("}}")
        && !suffix.contains(['{', '}', '\n', '\r', '"', '/', '?', '&', '#'])
    {
        caret + suffix.len() + 2
    } else {
        caret + usize::from(tail.starts_with('}'))
    };
    Some((start..end, query.trim()))
}

impl Hover<'_> {
    pub(in crate::desk) fn complete(&mut self, ui: &mut Ui<'_>, input: Control, text: &str) {
        let state = &self.completion;
        let continuing = state.previous == Some(input.id());
        let over_list = continuing
            && ui
                .pointer()
                .is_some_and(|(x, y)| state.bounds.contains(x, y));
        if !(input.focused() || over_list && (ui.input().down || ui.input().released))
            || !(input.changed() || continuing)
            || state.key == Some(Key::Escape)
            || !ui.input().preedit.is_empty()
            || ui.input().secondary
            || ui.input().pressed && !over_list
        {
            return;
        }
        let Some(sel) = ui.text_selection(&input).filter(|s| s.caret == s.anchor) else {
            return;
        };
        let Some((range, query)) = target(text, sel.caret) else {
            return;
        };
        let Ok(mut names) =
            variable_candidates(self.manifest, (&self.service, &self.folder), self.ctx)
        else {
            return;
        };
        if self.signing {
            for name in ["$path", "$body"] {
                names.insert(name.into(), ("内置动态变量".into(), false));
            }
        }
        let query = query.to_lowercase();
        let mut matches: Vec<_> = names
            .into_iter()
            .filter_map(|(name, source)| {
                let offset = name.to_lowercase().find(&query)?;
                Some(((offset != 0, name.starts_with('$')), name, source))
            })
            .collect();
        matches.sort_by_key(|m| m.0);
        let count = matches.len();
        let reset = !continuing || input.changed();
        let mut selected_row = if reset {
            0
        } else {
            state.selected.min(count.saturating_sub(1))
        };
        let mut pick = None;
        if count > 0 {
            match state.key {
                Some(Key::Up) => selected_row = (selected_row + count - 1) % count,
                Some(Key::Down) => selected_row = (selected_row + 1) % count,
                Some(Key::Enter) => pick = Some(selected_row),
                _ => {}
            }
        }
        let reveal = reset || state.selected != selected_row;
        let t = ui.theme();
        let (_, panel) = ui
            .overlay_for(&input, Place::Below(sel.caret_rect))
            .w(368)
            .p(4)
            .bg(t.surface)
            .rounded(8)
            .bordered()
            .shadow_md()
            .children_with_response(|ui| {
                if count == 0 {
                    ui.row().h(30).px(8).items_center().children(|ui| {
                        ui.text(tr("没有匹配的变量")).muted().text_sm();
                    });
                    return;
                }
                let list = ui
                    .list(count)
                    .row_height(30)
                    .h(count.min(7) as f32 * 30.)
                    .show(|ui, i| {
                        let (_, name, (label, local)) = &matches[i];
                        let (source, target) = self.source(label, name);
                        let (_, row) = ui
                            .row()
                            .w_fill()
                            .h(28)
                            .px(8)
                            .gap(8)
                            .rounded(5)
                            .items_center()
                            .bg(if i == selected_row {
                                selected(t)
                            } else {
                                t.surface
                            })
                            .hover(|s| s.bg(t.muted))
                            .children_with_response(|ui| {
                                ui.text(name).truncate().w_fill();
                                ui.column().max_w(160).children(|ui| {
                                    ui.text(source).muted().text_sm().truncate();
                                });
                                if target.is_some() {
                                    variables::badge(
                                        ui,
                                        if *local {
                                            variables::Storage::Project
                                        } else {
                                            variables::Storage::Shared
                                        },
                                    );
                                }
                            });
                        if row.clicked() {
                            pick = Some(i);
                        }
                    });
                if reveal {
                    ui.scroll_to_row(&list, selected_row);
                }
            });
        if let Some(i) = pick {
            ui.focus(&input);
            ui.replace_text(&input, range, &format!("{{{{{}}}}}", matches[i].1));
        } else {
            self.completion.active = Some(input);
            self.completion.bounds = panel.rect();
            self.completion.selected = selected_row;
            self.completion.has_matches = count > 0;
        }
    }
}

#[test]
fn variable_completion_preserves_context() {
    for (prefix, suffix, expected) in [
        ("前缀/{{fo", "o}}/后缀", "前缀/{{foo}}/后缀"),
        ("{{fo", "}/{{bar}}", "{{foo}}/{{bar}}"),
        ("{{fo", "?a={{bar}}", "{{foo}}?a={{bar}}"),
        (r#"{"id":{{fo"#, "}", r#"{"id":{{foo}}}"#),
        (r#"{"a":{"id":{{fo"#, "}}", r#"{"a":{"id":{{foo}}}}"#),
        (r#"{"id":{{fo"#, "}}}", r#"{"id":{{foo}}}"#),
    ] {
        let mut text = format!("{prefix}{suffix}");
        let (range, query) = target(&text, prefix.len()).unwrap();
        assert_eq!(query, "fo");
        text.replace_range(range, "{{foo}}");
        assert_eq!(text, expected);
    }
    for text in ["{", "{{foo}}", "{{a\n", "{{a}", "{{a{"] {
        assert!(target(text, text.len()).is_none());
    }
}
