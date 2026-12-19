use super::*;
use rune::{Align, Icon, Span, icon, rich};

macro_rules! workspace_icon {
    ($name:ident, $body:literal) => {
        static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}
// Glyph paths shared with the Clew Electron workbench.
workspace_icon!(
    FOLDER,
    r#"<path d="M3 7V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>"#
);
workspace_icon!(
    OPEN_FOLDER,
    r#"<path d="M3 18V5a1 1 0 0 1 1-1h6l2 3h7a1 1 0 0 1 1 1v3M3 18l2.3-6.3a1 1 0 0 1 .9-.7h14.4a1 1 0 0 1 1 1.4l-2.2 6a2 2 0 0 1-1.9 1.6H5a2 2 0 0 1-2-2Z"/>"#
);
workspace_icon!(FILE, r#"<path d="M6 3h8l5 5v13H6zM14 3v6h5"/>"#);
workspace_icon!(
    DIFF,
    r#"<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M14 4v16M6 10h5M8.5 7.5v5M16 11h3"/>"#
);
workspace_icon!(REFRESH, r#"<path d="M20 9a8 8 0 1 0 .2 6M20 4v5h-5"/>"#);
workspace_icon!(
    SEARCH,
    r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 5 5"/>"#
);
workspace_icon!(PLUS, r#"<path d="M12 5v14M5 12h14"/>"#);
workspace_icon!(CLOSE, r#"<path d="m6 6 12 12M18 6 6 18"/>"#);
workspace_icon!(DOWN, r#"<path d="m7 10 5 5 5-5"/>"#);
workspace_icon!(RIGHT, r#"<path d="m10 6 6 6-6 6"/>"#);
workspace_icon!(
    BRANCH,
    r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="7" r="2"/><path d="M6 7v10m0-3c7 0 12-2 12-5"/>"#
);

fn face(t: Tokens, light: &str, dark: &str) -> Color {
    rgb(if t.conversation == rgb("#ffffff") {
        light
    } else {
        dark
    })
}

fn separator(t: Tokens) -> El {
    el().w_full().h(1.).shrink_by(0.).fill(t.rule)
}

fn press(
    key: impl Into<String>,
    help: impl Into<String>,
    t: Tokens,
    action: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(help.into())
        .focusable(true)
        .h(28.)
        .center_y()
        .radius(6.)
        .hover(t.hover)
        .press(t.selected)
        .on_press(action)
}

fn glyph(i: &'static Icon, pt: f32, color: Color) -> El {
    icon(i, pt).color(color).a11y_hidden().shrink_by(0.)
}

fn select(s: &mut Window, pane: Pane) {
    s.workspace_new_tab_active = false;
    s.pane = pane;
    match pane {
        Pane::Files => {
            s.workspace_files_open = Some(true);
            s.dispatch(Action::Files(String::new()));
        }
        Pane::Review => {
            s.workspace_review_open = true;
            s.dispatch(Action::Changes);
        }
        Pane::Children => s.dispatch(Action::Children),
    }
}

fn activate_new(s: &mut Window) {
    s.workspace_new_tab = Some(true);
    s.workspace_new_tab_active = true;
}

fn close_tab(s: &mut Window, pane: Option<Pane>) {
    match pane {
        None => s.workspace_new_tab = Some(false),
        Some(Pane::Files) => s.workspace_files_open = Some(false),
        Some(Pane::Review) => s.workspace_review_open = false,
        Some(Pane::Children) => {}
    }
    if (pane.is_none() && s.workspace_new_tab_active)
        || (!s.workspace_new_tab_active && pane == Some(s.pane))
    {
        if s.workspace_files_open.unwrap_or(true) {
            select(s, Pane::Files);
        } else if s.workspace_review_open {
            select(s, Pane::Review);
        } else {
            activate_new(s);
        }
    }
}

fn tab(s: &Window, t: Tokens, pane: Option<Pane>, symbol: &'static Icon, name: &'static str) -> El {
    let key = match pane {
        Some(Pane::Review) => "pane:Review".into(),
        None => "workspace-new-tab".into(),
        _ => format!("pane:{name}"),
    };
    let selected = match pane {
        None => s.workspace_new_tab_active,
        Some(pane) => !s.workspace_new_tab_active && s.pane == pane,
    };
    row()
        .key(format!("workspace-tab-frame:{key}"))
        .w(100.)
        .min_w(53.)
        .h(31.)
        .gap(1.)
        .radius(8.)
        .center_y()
        .fill(if selected {
            t.message
        } else {
            Color::TRANSPARENT
        })
        .child(
            press(key, name, t, move |s, _| match pane {
                Some(pane) => select(s, pane),
                None => activate_new(s),
            })
            .role("tab")
            .h(31.)
            .min_w(0.)
            .grow(1.)
            .pl(7.)
            .gap(4.)
            .child(glyph(symbol, 14., t.ink))
            .child(label(name, 12., 400., t.ink).truncate_fade().a11y_hidden()),
        )
        .child(
            press(
                format!("workspace-close:{name}"),
                format!("{}: {name}", s.label("Close this tab", "关闭此标签页")),
                t,
                move |s, _| close_tab(s, pane),
            )
            .w(20.)
            .h(24.)
            .pl(4.)
            .shrink_by(0.)
            .child(glyph(&CLOSE, 14., t.muted)),
        )
}

fn new_tab(s: &Window, t: Tokens) -> El {
    let tile = |key, name, image, pane| {
        press(key, name, t, move |s, _| {
            select(s, pane);
        })
        .grow(1.)
        .min_w(0.)
        .h(70.)
        .pl(12.)
        .gap(10.)
        .border(1., t.rule)
        .child(glyph(image, 16., t.muted))
        .child(label(name, 13., 400., t.ink).a11y_hidden())
    };
    col()
        .w_full()
        .h_full()
        .px(18.)
        .pt(128.)
        .gap(14.)
        .child(label(s.label("Open", "打开"), 13., 500., t.muted))
        .child(
            row()
                .gap(8.)
                .w_full()
                .child(tile(
                    "workspace-open-files",
                    s.label("Files", "文件"),
                    &FOLDER,
                    Pane::Files,
                ))
                .child(tile(
                    "workspace-open-changes",
                    s.label("Changes", "更改"),
                    &DIFF,
                    Pane::Review,
                )),
        )
}

fn heading(
    title: &str,
    symbol: &'static Icon,
    refresh: &'static str,
    review: bool,
    t: Tokens,
) -> El {
    row()
        .key(if review {
            "changes-heading"
        } else {
            "directory-heading"
        })
        .w_full()
        .h(if review { 30. } else { 39. })
        .pl(12.)
        .pr(13.)
        .gap(8.)
        .center_y()
        .child(glyph(symbol, 16., if review { t.muted } else { t.ink }))
        .child(label(title, 14., 600., t.ink).truncate_fade())
        .child(spacer())
        .child(
            press(
                if review {
                    "refresh-changes"
                } else {
                    "refresh-files"
                },
                refresh,
                t,
                move |s, _| {
                    if review {
                        s.dispatch(Action::Changes);
                    } else {
                        s.dispatch(Action::Files(s.vm.folder.clone()));
                    }
                },
            )
            .w(30.)
            .px(7.)
            .child(glyph(&REFRESH, 16., t.muted)),
        )
}

fn tree_entries(s: &Window, path: &str, depth: usize, filter: &str, t: Tokens) -> Vec<El> {
    let list = if s.vm.folder == path {
        s.vm.files.as_slice()
    } else {
        s.file_tree_cache
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let mut rows = Vec::new();
    for (index, file) in list.iter().enumerate() {
        let path = file.path.clone();
        let name = basename(&path).to_string();
        let is_dir = file.kind == EntryKind::Directory;
        let opened = is_dir && s.file_tree_open.contains(&path);
        if !filter.is_empty() && !path.to_lowercase().contains(filter) && !opened {
            continue;
        }
        let key = if depth == 0 {
            format!("file:{index}")
        } else {
            format!("file:{path}")
        };
        let content = if is_dir {
            let target = path.clone();
            press(key, name.clone(), t, move |s, _| {
                if !s.file_tree_open.remove(&target) {
                    s.file_tree_open.insert(target.clone());
                    s.dispatch(Action::Files(target.clone()));
                }
            })
        } else {
            row().key(key).h(30.).center_y()
        };
        rows.push(
            content
                .h(30.)
                .w_full()
                .pl(4. + 16. * depth as f32)
                .gap(7.)
                .role("treeitem")
                .child(if is_dir {
                    glyph(if opened { &DOWN } else { &RIGHT }, 13., t.muted)
                } else {
                    el().w(13.).h(13.).shrink_by(0.)
                })
                .child(glyph(
                    if is_dir {
                        if opened { &OPEN_FOLDER } else { &FOLDER }
                    } else {
                        &FILE
                    },
                    16.,
                    t.muted,
                ))
                .child(label(name, 14., 400., t.ink).truncate_fade()),
        );
        if opened && depth < 48 {
            rows.extend(tree_entries(s, &path, depth + 1, filter, t));
        }
    }
    rows
}

fn files(s: &Window, t: Tokens) -> El {
    let name = s.vm.repo.as_deref().map(basename).unwrap_or("");
    let mut content = col().w_full().gap(8.).padding(8.);
    let help = s.label("Find files", "筛选文件");
    content = content.child(
        row()
            .key("file-search")
            .h(32.)
            .w_full()
            .px(8.)
            .gap(8.)
            .center_y()
            .radius(6.)
            .border(1., t.rule)
            .child(glyph(&SEARCH, 14., t.muted))
            .child(
                text_input(&s.file_filter, font(14., 400.))
                    .grow(1.)
                    .min_w(0.)
                    .h(30.)
                    .key("find-files")
                    .label(help)
                    .placeholder(help, t.muted)
                    .color(t.ink)
                    .on_edit(|s: &mut Window| &mut s.file_filter),
            ),
    );
    let mut entries = col().w_full().key("file-tree").role("tree").pl(4.);
    let filter = s.file_filter.text.to_string();
    if filter.trim().is_empty() {
        for entry in tree_entries(s, "", 0, "", t) {
            entries = entries.child(entry);
        }
    } else if s.vm.file_matches.0 == filter {
        for (i, entry) in s.vm.file_matches.1.iter().enumerate() {
            entries = entries.child(
                row()
                    .key(format!("file-result:{i}"))
                    .h(30.)
                    .w_full()
                    .gap(7.)
                    .center_y()
                    .role("treeitem")
                    .child(glyph(&FILE, 16., t.muted))
                    .child(path_label(&entry.path, false, t)),
            );
        }
    }

    col()
        .w_full()
        .h_full()
        .child(heading(
            name,
            &OPEN_FOLDER,
            s.label("Refresh folders", "刷新目录"),
            false,
            t,
        ))
        .child(separator(t))
        .child(
            col()
                .key("workspace-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(content.child(entries)),
        )
}

#[derive(Debug, PartialEq, Eq)]
enum DiffKind {
    Chunk,
    Add,
    Del,
    Context,
    Meta,
}

struct DiffRow<'a> {
    text: &'a str,
    kind: DiffKind,
    before: Option<usize>,
    after: Option<usize>,
}

fn range(text: &str, sign: char) -> Option<(usize, usize)> {
    let text = text.strip_prefix(sign)?;
    match text.split_once(',') {
        Some((first, length)) => Some((first.parse().ok()?, length.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

fn visible_diff(patch: &str) -> Vec<DiffRow<'_>> {
    let (mut before, mut after, mut old_left, mut new_left) = (0usize, 0usize, 0usize, 0usize);
    let mut rows = Vec::new();
    for text in patch.split_terminator('\n') {
        let mut row = DiffRow {
            text,
            kind: DiffKind::Meta,
            before: None,
            after: None,
        };
        if let Some(hunk) = text
            .strip_prefix("@@ ")
            .and_then(|s| s.split_once(" @@"))
            .map(|(left, _)| left)
            && let Some((old, new)) = hunk.split_once(' ')
            && let (Some((old_start, old_count)), Some((new_start, new_count))) =
                (range(old, '-'), range(new, '+'))
        {
            (before, old_left, after, new_left) = (old_start, old_count, new_start, new_count);
            row.kind = DiffKind::Chunk;
        } else if text.starts_with('+') && new_left > 0 {
            row.kind = DiffKind::Add;
            row.after = Some(after);
            after = after.saturating_add(1);
            new_left -= 1;
        } else if text.starts_with('-') && old_left > 0 {
            row.kind = DiffKind::Del;
            row.before = Some(before);
            before = before.saturating_add(1);
            old_left -= 1;
        } else if text.starts_with(' ') && old_left > 0 && new_left > 0 {
            row.kind = DiffKind::Context;
            row.before = Some(before);
            row.after = Some(after);
            before = before.saturating_add(1);
            after = after.saturating_add(1);
            old_left -= 1;
            new_left -= 1;
        }
        rows.push(row);
    }
    if let Some(first) = rows.iter().position(|r| r.kind == DiffKind::Chunk) {
        let mut i = 0;
        rows.retain(|r| {
            let show = i >= first
                || !["diff --git ", "index ", "--- ", "+++ "]
                    .iter()
                    .any(|p| r.text.starts_with(p));
            i += 1;
            show
        });
    }
    rows
}

fn font_code(content: &str, color: Color) -> El {
    rich(content.to_owned(), vec![Span::new(0, content.len()).mono()])
        .font(font(12., 400.))
        .color(color)
}

fn diff_code(s: &Window, t: Tokens, rows: &[DiffRow<'_>], width: f32) -> El {
    let mut code = col().key("unified-diff").w_full().fill(t.conversation);
    if !s.review_wrap {
        let widest = rows
            .iter()
            .map(|line| {
                line.text
                    .chars()
                    .map(|c| {
                        if c == '\t' {
                            4
                        } else if c.is_ascii() {
                            1
                        } else {
                            2
                        }
                    })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        code = code
            .min_w(width.max(100.0 + widest as f32 * 7.4))
            .shrink_by(0.);
    }
    for line in rows {
        let fg = if line.kind == DiffKind::Chunk {
            face(t, "#24558f", "#a2ccff")
        } else {
            t.ink
        };
        let bg = match line.kind {
            DiffKind::Chunk => t.message,
            DiffKind::Add => face(t, "#eaf5ed", "#23352b"),
            DiffKind::Del => face(t, "#f9edf0", "#3a292e"),
            _ => Color::TRANSPARENT,
        };
        let gutter = |n: Option<usize>| {
            font_code(&n.map(|n| n.to_string()).unwrap_or_default(), t.muted)
                .align(Align::End)
                .w(36.)
                .pr(4.)
                .shrink_by(0.)
        };
        let line_text = font_code(&line.text.replace('\t', "    "), fg)
            .grow(1.)
            .min_w(0.);
        code = code.child(
            row()
                .w_full()
                .min_h(19.2)
                .center_y()
                .fill(bg)
                .child(gutter(line.before))
                .child(gutter(line.after))
                .child(el().w(18.).shrink_by(0.))
                .child(if s.review_wrap {
                    line_text.wrap()
                } else {
                    line_text
                }),
        );
    }
    let view = col().key("review-horizontal-scroll").w_full().min_w(0.);
    let view = if s.review_wrap { view } else { view.scroll_x() };
    view.child(code)
}

fn status(s: &Window, file: &clew_workspace::ChangedFile, t: Tokens) -> (&'static str, Color) {
    let green = face(t, "#246842", "#a0dcb3");
    if file.status == "??" {
        (s.label("Untracked", "未跟踪"), green)
    } else if file.status.contains('U') || matches!(file.status.as_str(), "AA" | "DD") {
        (s.label("Conflict", "冲突"), face(t, "#714809", "#f5c576"))
    } else if file.status.as_bytes().get(1) == Some(&b'D')
        || (file.status.starts_with('D') && !file.unstaged)
    {
        (s.label("Deleted", "已删除"), t.danger)
    } else if file.status.contains('A') {
        (s.label("Added", "新增"), green)
    } else {
        (s.label("Modified", "修改"), t.muted)
    }
}

fn path_label(path: &str, bold: bool, t: Tokens) -> El {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    row()
        .grow(1.)
        .min_w(0.)
        .center_y()
        .gap(8.)
        .child(label(name, 13., if bold { 600. } else { 400. }, t.ink).truncate_fade())
        .child(label(parent, 12., 400., t.muted).truncate_fade())
}

fn review(s: &Window, t: Tokens, width: f32) -> El {
    let review_bg = face(t, "#f8f9fb", "#222830");
    let mut scope = row()
        .w_full()
        .h(32.)
        .center_y()
        .pl(12.)
        .pr(8.)
        .gap(if width <= 285. { 4. } else { 8. })
        .child(if width <= 285. {
            el().w(0.)
        } else {
            glyph(&BRANCH, 16., t.muted)
        })
        .child(
            label(
                s.label("Entire local worktree", "整个本地工作树"),
                12.,
                400.,
                t.muted,
            )
            .truncate_fade(),
        )
        .child(
            label(
                format!("· {}", s.label("Uncommitted", "未提交")),
                12.,
                400.,
                t.muted,
            )
            .truncate_fade(),
        )
        .child(spacer());
    if !s.vm.changes.is_empty() {
        let caption = format!("{} {}", s.label("Files", "文件"), s.vm.changes.len());
        scope = scope.child(
            press("review-files-toggle", caption.clone(), t, |s, _| {
                s.review_hide_files = !s.review_hide_files;
            })
            .px(8.)
            .gap(4.)
            .child(label(caption, 12., 400., t.ink))
            .child(glyph(
                if s.review_hide_files { &RIGHT } else { &DOWN },
                13.,
                t.ink,
            )),
        );
    }
    let mut content = col()
        .key("workspace-content")
        .w_full()
        .fill(review_bg)
        .child(scope);
    if !s.review_hide_files && !s.vm.changes.is_empty() {
        let count = s.vm.changes.len();
        let mut choices = col().key("review-file-list").w_full().pl(8.).pr(23.).pb(4.);
        for (i, change) in s.vm.changes.iter().enumerate() {
            let path = change.path.clone();
            let (display, color) = status(s, change, t);
            let selected = s.vm.patch.as_ref().is_some_and(|p| p.path == path);
            choices = choices.child(
                press(format!("change:{i}"), path.clone(), t, move |s, _| {
                    s.dispatch(Action::Patch(path.clone()))
                })
                .w_full()
                .px(8.)
                .gap(8.)
                .fill(if selected {
                    t.selected
                } else {
                    Color::TRANSPARENT
                })
                .child(glyph(&FILE, 14., t.muted))
                .child(path_label(&change.path, false, t))
                .child(label(display, 12., 400., color)),
            );
        }
        content = content.child(if count > 6 {
            col()
                .w_full()
                .h(168.)
                .scroll(ScrollSpec::default())
                .child(choices)
        } else {
            choices
        });
    }
    if let Some(patch) = &s.vm.patch {
        let rows = visible_diff(&patch.patch);
        let plus = rows.iter().filter(|r| r.kind == DiffKind::Add).count();
        let minus = rows.iter().filter(|r| r.kind == DiffKind::Del).count();
        let mut ident =
            row()
                .w_full()
                .h(31.)
                .center_y()
                .gap(8.)
                .child(path_label(&patch.path, true, t));
        if patch.truncated {
            ident = ident.child(label(s.label("Preview", "预览"), 12., 400., t.muted));
        }
        if plus > 0 {
            ident = ident.child(label(
                format!("+{plus}"),
                12.,
                400.,
                face(t, "#246842", "#a0dcb3"),
            ));
        }
        if minus > 0 {
            ident = ident.child(label(format!("−{minus}"), 12., 400., t.danger));
        }
        let state =
            s.vm.changes
                .iter()
                .find(|f| f.path == patch.path)
                .map(|f| {
                    if f.status == "??" {
                        s.label("Untracked", "未跟踪").to_string()
                    } else {
                        [
                            f.staged.then(|| s.label("Staged", "已暂存")),
                            f.unstaged.then(|| s.label("Unstaged", "未暂存")),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ")
                    }
                })
                .unwrap_or_default();
        let wrap = s.label("Wrap lines", "长行换行");
        let mut meta = row()
            .w_full()
            .h(28.)
            .gap(8.)
            .center_y()
            .child(label(state, 12., 400., t.muted));
        if patch.truncated {
            meta = meta.child(label(
                s.label("Truncated preview", "预览已截断"),
                12.,
                400.,
                face(t, "#714809", "#f5c576"),
            ));
        }
        meta = meta.child(spacer()).child(
            press("review-wrap", wrap, t, |s, _| {
                s.review_wrap = !s.review_wrap
            })
            .px(8.)
            .fill(if s.review_wrap {
                t.hover
            } else {
                Color::TRANSPARENT
            })
            .child(label(wrap, 12., 400., t.muted)),
        );
        content = content
            .child(separator(t))
            .child(col().w_full().pl(12.).pr(8.).child(ident).child(meta))
            .child(separator(t));
        content = content.child(if patch.binary {
            col()
                .w_full()
                .padding(12.)
                .gap(4.)
                .child(label(
                    s.label("Binary file", "二进制文件"),
                    13.,
                    600.,
                    t.ink,
                ))
                .child(label(
                    s.label(
                        "No displayable text diff for this file.",
                        "此文件没有可显示的文本差异。",
                    ),
                    12.,
                    400.,
                    t.muted,
                ))
        } else {
            diff_code(s, t, &rows, width)
        });
    }
    col()
        .w_full()
        .h_full()
        .child(
            heading(
                s.label("Changes", "更改"),
                &DIFF,
                s.label("Refresh changes", "刷新更改"),
                true,
                t,
            )
            .fill(review_bg),
        )
        .child(separator(t))
        .child(
            col()
                .key("workspace-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(content),
        )
}

pub(super) fn workspace(s: &Window, t: Tokens, width: f32) -> El {
    let mut tabs = row()
        .key("workspace-tabs")
        .w_full()
        .h(47.)
        .px(9.)
        .gap(3.)
        .center_y()
        .shrink_by(0.);
    if s.workspace_new_tab.unwrap_or(true) {
        tabs = tabs.child(tab(s, t, None, &PLUS, s.label("New tab", "新标签页")));
    }
    if s.workspace_files_open.unwrap_or(true) {
        tabs = tabs.child(tab(
            s,
            t,
            Some(Pane::Files),
            &FOLDER,
            s.label("Files", "文件"),
        ));
    }
    if s.workspace_review_open || (s.pane == Pane::Review && !s.workspace_new_tab_active) {
        tabs = tabs.child(tab(
            s,
            t,
            Some(Pane::Review),
            &DIFF,
            s.label("Changes", "更改"),
        ));
    }
    if s.pane == Pane::Children && !s.workspace_new_tab_active {
        tabs = tabs.child(tab(
            s,
            t,
            Some(Pane::Children),
            &BRANCH,
            s.label("Child records", "子代理记录"),
        ));
    }
    tabs = tabs.child(
        press(
            "workspace-add-tab",
            s.label("New tab", "新标签页"),
            t,
            |s, _| activate_new(s),
        )
        .w(26.)
        .h(28.)
        .pl(6.)
        .shrink_by(0.)
        .child(glyph(&PLUS, 15., t.muted)),
    );
    let content = if s.workspace_new_tab_active {
        new_tab(s, t).key("workspace-home-page")
    } else {
        match s.pane {
            Pane::Files => files(s, t).key("workspace-files-page"),
            Pane::Review => review(s, t, width).key("workspace-changes-page"),
            Pane::Children => {
                let mut content = col().w_full().gap(4.).padding(12.);
                for (i, child) in s.vm.child_records.iter().enumerate() {
                    let id = value(child, &["id", "childId", "child_id"]).to_owned();
                    let title = value(
                        child,
                        &["title", "text", "name", "id", "childId", "child_id"],
                    );
                    if id.is_empty() {
                        content = content.child(label(title, 13., 400., t.ink).wrap());
                    } else {
                        content = content.child(item(
                            format!("child:{i}"),
                            title,
                            false,
                            t,
                            move |s, _| s.dispatch(Action::Child(id.clone())),
                        ));
                    }
                }
                col()
                    .key("workspace-scroll")
                    .w_full()
                    .h_full()
                    .scroll(ScrollSpec::default())
                    .child(content)
            }
        }
    };
    col()
        .key("workspace")
        .w(width)
        .h_full()
        .shrink_by(0.)
        .fill(t.conversation)
        .child(tabs)
        .child(separator(t))
        .child(col().w_full().grow(1.).min_h(0.).child(content))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_unified_diff_has_real_horizontal_extent_when_not_wrapped() {
        let mut state = Window::default();
        super::super::review(&mut state);
        state.vm.patch.as_mut().unwrap().patch =
            format!("@@ -1 +1 @@\n-before\n+{}\n", "long line ".repeat(130));
        let mut rt = spec()
            .with_state(state)
            .headless_runtime((1200., 800.), rune::Env::new(false, 1.));
        rt.frame(0.);
        let area = |runtime: &_| {
            let elements = rune::Runtime::<Window>::elements(runtime);
            let width = |key| {
                elements
                    .iter()
                    .find(|node| node.key.as_deref() == Some(key))
                    .unwrap()
                    .rect[2]
            };
            (width("review-horizontal-scroll"), width("unified-diff"))
        };
        let (viewport, wide) = area(&rt);
        assert!(
            wide > 2.0 * viewport,
            "wide content must not be clipped to the viewport"
        );
        rt.update(|s, _| s.review_wrap = true);
        rt.frame(0.05);
        let (viewport, wrapped) = area(&rt);
        assert!(
            (viewport - wrapped).abs() < 2.0,
            "wrapped content must fit the viewport"
        );
    }
    #[test]
    fn unified_diff_distinguishes_hunk_content_from_file_headers() {
        let rows = visible_diff(
            "diff --git a/a b/a\nindex 1..2\n--- a/a\n+++ b/a\n@@ -9,2 +10,2 @@\n--- original\n+++ replacement\n keep\n\\ No newline at end of file\n",
        );
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].kind, DiffKind::Chunk);
        assert_eq!(
            (rows[1].kind == DiffKind::Del, rows[1].before),
            (true, Some(9))
        );
        assert_eq!(
            (rows[2].kind == DiffKind::Add, rows[2].after),
            (true, Some(10))
        );
        assert_eq!((rows[3].before, rows[3].after), (Some(10), Some(11)));
        assert_eq!(rows[4].kind, DiffKind::Meta);
    }
}
