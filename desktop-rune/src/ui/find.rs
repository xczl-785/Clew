//! Search the same visible transcript surfaces as Electron, independent of
//! virtualization, transport, and the saved-session catalogue.
use super::*;
use rune_kit_core::markdown;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Find {
    pub(super) open: bool,
    pub(super) input: TextEdit,
    query: String,
    matches: Vec<(usize, Vec<Range<usize>>)>,
    active: usize,
    rows: Option<std::sync::Arc<Vec<Value>>>,
}

fn canonical(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ς', "σ")
}
fn plain_hit(s: &str, q: &str) -> Option<Range<usize>> {
    let mut normalized = String::new();
    let mut projection = Vec::new();
    let mut blank = true;
    let mut iter = s.char_indices().peekable();
    while let Some((at, ch)) = iter.next() {
        let end = iter.peek().map_or(s.len(), |p| p.0);
        if ch.is_whitespace() {
            if blank {
                continue;
            }
            blank = true;
            normalized.push(' ');
            projection.push(at..end);
        } else {
            blank = false;
            let start = normalized.len();
            normalized.extend(ch.to_lowercase().map(|c| if c == 'ς' { 'σ' } else { c }));
            projection.extend((start..normalized.len()).map(|_| at..end));
        }
    }
    let start = normalized.find(q)?;
    Some(projection[start].start..projection[start + q.len() - 1].end)
}

fn scan(row: &Value, q: &str) -> Option<Vec<Range<usize>>> {
    let text = value(row, &["text", "content", "toolName", "tool", "name"]);
    match row["kind"].as_str()? {
        "assistant" => markdown::find(text, q, markdown::Case::Insensitive)
            .into_iter()
            .next(),
        "user" | "tool" | "tool_call" | "tool_output" => plain_hit(text, q).map(|hit| vec![hit]),
        _ => None,
    }
}

impl Find {
    fn synchronize(&mut self, rows: &std::sync::Arc<Vec<Value>>) -> bool {
        let next = canonical(&self.input.text);
        if next == self.query
            && self
                .rows
                .as_ref()
                .is_some_and(|source| std::sync::Arc::ptr_eq(source, rows))
        {
            return false;
        }
        let same_query = self.query == next;
        let prior = self.matches.get(self.active).map(|hit| hit.0);
        self.query = next;
        self.rows = Some(rows.clone());
        self.matches.clear();
        self.active = 0;
        if !self.query.is_empty() {
            self.matches.extend(
                rows.iter()
                    .enumerate()
                    .filter_map(|(row, v)| scan(v, &self.query).map(|ranges| (row, ranges))),
            );
            if same_query && let Some(row) = prior {
                self.active = self.matches.iter().position(|v| v.0 == row).unwrap_or(0);
            }
        }
        true
    }

    pub(super) fn mark(&self, row: usize) -> Option<&[Range<usize>]> {
        let (i, spans) = self.matches.get(self.active)?;
        (self.open && *i == row).then_some(spans)
    }
}

fn navigate(s: &Window, tx: &mut Tx) {
    if let Some((row, _)) = s.find.matches.get(s.find.active) {
        let parent = s.vm.thread.as_deref().unwrap_or("new");
        tx.scroll_into_view(format!("{parent}:{row}"));
    }
}

pub(crate) fn update(s: &mut Window, tx: &mut Tx) -> bool {
    if s.find.open && s.find.synchronize(&s.vm.conversation.rows) {
        navigate(s, tx);
        return true;
    }
    false
}

pub(super) fn toggle(s: &mut Window, tx: &mut Tx) {
    if s.find.open {
        close(s, tx);
    } else if !s.vm.conversation.rows.is_empty() {
        s.find.open = true;
        tx.focus("thread-find-input", false);
    }
}
pub(super) fn close(s: &mut Window, tx: &mut Tx) {
    s.find = Find::default();
    tx.focus("thread-find-toggle", false);
}
fn cycle(s: &mut Window, tx: &mut Tx, next: bool) {
    let n = s.find.matches.len();
    if n != 0 {
        s.find.active = (s.find.active + if next { 1 } else { n - 1 }) % n;
        navigate(s, tx);
    }
}
pub(super) fn bar(s: &Window, t: Tokens) -> El {
    let label_text = s.label("Find in conversation", "在当前对话查找");
    let count = if s.find.input.text.is_empty() {
        String::new()
    } else if s.find.matches.is_empty() {
        "0 / 0".into()
    } else {
        format!(
            "{} / {}{}",
            s.find.active + 1,
            s.find.matches.len(),
            if s.cn() { " 条" } else { "" }
        )
    };
    let field = row()
        .key("thread-find-field")
        .grow(1.)
        .min_w(65.)
        .h(30.)
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(7.)
        .border(1., t.edge)
        .fill(t.canvas)
        .focus_ring_for("thread-find-input", 2., 1., t.focus)
        .child(glyph("search", 15., t.native_quiet))
        .child(
            text_input(&s.find.input, font(13., 400.))
                .key("thread-find-input")
                .label(label_text)
                .placeholder(label_text, t.native_quiet)
                .color(t.native_ink)
                .grow(1.)
                .min_w(0.)
                .on_edit(|s: &mut Window| &mut s.find.input)
                .on_key_preview(|s: &mut Window, e, tx| {
                    match e.key {
                        rune::Key::Up => cycle(s, tx, false),
                        rune::Key::Down => cycle(s, tx, true),
                        rune::Key::Enter if e.mods.shift => cycle(s, tx, false),
                        _ => return false,
                    }
                    true
                })
                .on_submit(|s: &mut Window, tx: &mut Tx| cycle(s, tx, true)),
        );
    col()
        .key("thread-find-bar")
        .w_full()
        .px(15.)
        .pt(8.)
        .pb(6.)
        .items_center()
        .fill(t.surface)
        .child(
            row()
                .w_full()
                .max_w(710.)
                .gap(5.)
                .center_y()
                .child(field)
                .child(
                    row()
                        .w(47.)
                        .justify_center()
                        .child(label(count, 12., 400., t.native_quiet)),
                )
                .child(
                    icon_button(
                        "thread-find-previous",
                        s.label("Previous match", "上一条匹配"),
                        "up",
                        t,
                        |s, tx| cycle(s, tx, false),
                    )
                    .disabled(s.find.matches.is_empty()),
                )
                .child(
                    icon_button(
                        "thread-find-next",
                        s.label("Next match", "下一条匹配"),
                        "down",
                        t,
                        |s, tx| cycle(s, tx, true),
                    )
                    .disabled(s.find.matches.is_empty()),
                )
                .child(icon_button(
                    "thread-find-close",
                    s.label("Close", "关闭"),
                    "close",
                    t,
                    close,
                )),
        )
        .child(row().w_full().max_w(710.).h(23.).center_y().child(label(
            s.label(
                "Searches displayed content only; for tools, only titles.",
                "仅搜当前已显示内容；工具只搜标题。",
            ),
            11.,
            400.,
            t.native_quiet,
        )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn in_thread_find_mounts_only_target_rows_and_paints_native_markdown_ranges() {
        let mut state = Window::default();
        long(&mut state);
        std::sync::Arc::make_mut(&mut state.vm.conversation.rows)[260] = json!({"kind":"assistant", "text":"Across **the seam**.\n\n| Result |\n|---|\n| 混合表格 |" });
        let mut rt = spec()
            .with_state(state)
            .headless_runtime((1200., 800.), rune::Env::new(false, 1.));
        rt.frame(0.);
        assert!(rt.find("fixture-thread:260").is_none());
        rt.update(|s, tx| {
            toggle(s, tx);
            s.find.input.replace_text("混合表格");
            update(s, tx);
        });
        for n in 1..8 {
            rt.frame(n as f64 / 60.);
        }
        assert!(rt.find("fixture-thread:260").is_some(), "virtual seek");
        assert!(
            rt.find("fixture-thread:100").is_none(),
            "never mount all rows"
        );
        assert!(
            rt.elements().iter().any(|e| e.role == "mark"),
            "displayed table cell paints a native mark"
        );
        rt.update(|s, tx| close(s, tx));
        rt.frame(0.2);
        assert!(
            !rt.elements().iter().any(|e| e.role == "mark"),
            "close drops marks"
        );
    }
    #[test]
    fn find_uses_visible_markdown_table_cells_and_code_without_link_targets() {
        let row = json!({"kind":"assistant","text":"A **bold** edge.\n\n| Head |\n|---|\n| 混合表格 |\n\n```rust\nlet x = 2;\n```\n\n[label](https://secret.example)"});
        assert_eq!(scan(&row, "a bold").unwrap().len(), 2);
        assert!(scan(&row, "混合表格").is_some());
        assert!(scan(&row, "let x").is_some());
        assert!(scan(&row, "secret.example").is_none());
        assert!(
            scan(
                &json!({"kind":"subagent_feedback","text":"hidden payload"}),
                "hidden"
            )
            .is_none()
        );
        assert_eq!(plain_hit("·· A\tB 混合", "a b 混合"), Some(5..15));
    }
}
