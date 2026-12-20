//! Changes pane: scope, file chooser, diff identity and a native unified grid.
use super::{diff::*, workspace::*, *};
use clew_workspace::{ChangedFile, Patch};

fn base_row() -> El {
    row().w_full().center_y()
}
fn action(
    key: impl Into<String>,
    caption: impl Into<String>,
    t: Tokens,
    f: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    button_frame(key, caption, t, f)
        .h(28.)
        .px(8.)
        .gap(8.)
        .radius(6.)
}

fn status(s: &Window, file: &ChangedFile, t: Tokens) -> (&'static str, Color) {
    match file.status.as_str() {
        "??" => (s.label("Untracked", "未跟踪"), t.diff_positive),
        "AA" | "DD" => (s.label("Conflict", "冲突"), t.warning_fg),
        v if v.contains('U') => (s.label("Conflict", "冲突"), t.warning_fg),
        v if v.ends_with('D') || (v.starts_with('D') && !file.unstaged) => {
            (s.label("Deleted", "已删除"), t.danger)
        }
        v if v.contains('A') => (s.label("Added", "新增"), t.diff_positive),
        _ => (s.label("Modified", "修改"), t.muted),
    }
}

fn identity(path: &str, emphasized: bool, t: Tokens) -> El {
    let (place, basename) = path.rsplit_once('/').unwrap_or(("", path));
    let pane = row()
        .grow(1.)
        .min_w(0.)
        .center_y()
        .gap(if emphasized { 7. } else { 8. })
        .child(
            label(basename, 13., if emphasized { 600. } else { 400. }, t.ink)
                .font(font(13., if emphasized { 600. } else { 400. }).lh(18.))
                .min_w(0.)
                .truncate_fade(),
        );
    if place.is_empty() {
        pane
    } else {
        pane.child(
            label(place, 12., 400., t.muted)
                .grow(1.)
                .min_w(0.)
                .truncate_fade(),
        )
    }
}

fn scope(s: &Window, t: Tokens, width: f32) -> El {
    let compact = width <= 285.;
    let scope_label = row()
        .grow(1.)
        .min_w(0.)
        .center_y()
        .gap(if compact { 4. } else { 8. });
    let scope_label = if compact {
        scope_label
    } else {
        scope_label.child(workspace_glyph(&BRANCH, 16., t.muted))
    };
    let scope_label = scope_label
        .child(
            label(
                s.label("Entire local worktree", "整个本地工作树"),
                12.,
                400.,
                t.muted,
            )
            .min_w(0.)
            .truncate_fade(),
        )
        .child(
            label(
                format!("· {}", s.label("Uncommitted", "未提交")),
                12.,
                400.,
                t.muted,
            )
            .shrink_by(0.),
        );
    let mut view = base_row()
        .key("review-scope")
        .h(32.)
        .pl(12.)
        .pr(8.)
        .gap(if compact { 4. } else { 8. })
        .child(scope_label);
    if !s.vm.changes.is_empty() {
        let name = format!("{} {}", s.label("Files", "文件"), s.vm.changes.len());
        view = view.child(
            action("review-files-toggle", &name, t, |s, _| {
                s.review_hide_files = !s.review_hide_files
            })
            .shrink_by(0.)
            .gap(4.)
            .child(label(&name, 12., 400., t.ink))
            .child(workspace_glyph(
                if s.review_hide_files { &RIGHT } else { &DOWN },
                13.,
                t.ink,
            )),
        );
    }
    view
}

fn file_options(s: &Window, t: Tokens) -> Option<El> {
    if s.review_hide_files || s.vm.changes.is_empty() {
        return None;
    }
    let body = col()
        .w_full()
        .key("review-file-list")
        .pl(8.)
        .pr(23.)
        .pb(4.)
        .children(
            s.vm.changes
                .iter()
                .enumerate()
                .map(|(i, file)| {
                    let path = file.path.clone();
                    let selected = s.vm.patch.as_ref().is_some_and(|p| p.path == path);
                    let (state, color) = status(s, file, t);
                    action(format!("change:{i}"), &file.path, t, move |s, _| {
                        s.dispatch(Action::Patch(path.clone()))
                    })
                    .w_full()
                    .fill(if selected {
                        t.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .child(workspace_glyph(&FILE, 14., t.muted))
                    .child(identity(&file.path, false, t))
                    .child(label(state, 12., 400., color).shrink_by(0.))
                })
                .collect::<Vec<_>>(),
        );
    // Like CSS min(24vh, 168px), the available view caps the rail at six rows.
    Some(
        col()
            .w_full()
            .max_h(168.)
            .scroll(ScrollSpec::default())
            .child(body),
    )
}

fn line(t: Tokens, wrap: bool, data: &DiffRow<'_>, index: usize) -> El {
    let (foreground, background) = match data.kind {
        DiffKind::Chunk => (t.diff_chunk, t.message),
        DiffKind::Add => (t.ink, t.diff_add),
        DiffKind::Del => (t.ink, t.diff_delete),
        _ => (t.ink, Color::TRANSPARENT),
    };
    let mono = rune::TextStyle {
        family: rune::Family::Mono,
        ..font(12., 400.).lh(19.2)
    };
    let content = data.text.replace('\t', "    ");
    let gutter = |line_num: Option<usize>| {
        text(line_num.map(|n| n.to_string()).unwrap_or_default())
            .font(mono)
            .color(t.muted)
            .w(36.)
            .pr(4.)
            .shrink_by(0.)
            .align(rune::Align::End)
    };
    let code = text(content)
        .font(mono)
        .color(foreground)
        .pr(10.)
        .grow(1.)
        .min_w(0.);
    row()
        .key(format!("diff-line:{index}"))
        .w_full()
        .min_h(19.2)
        .items_start()
        .fill(background)
        .child(gutter(data.before))
        .child(gutter(data.after))
        .child(el().w(18.).shrink_by(0.))
        .child(if wrap { code.wrap() } else { code })
}

fn diff_grid(s: &Window, t: Tokens, rows: &[DiffRow<'_>], width: f32) -> El {
    let mut rail = col()
        .key("review-horizontal-scroll")
        .w_full()
        .min_w(0.)
        .grow(1.)
        .fill(t.conversation);
    let mut grid = col()
        .key("unified-diff")
        .label(s.label("File diff", "文件差异"))
        .w_full()
        .fill(t.conversation);
    if !s.review_wrap {
        let max_columns = rows
            .iter()
            .map(|row| {
                row.text
                    .chars()
                    .map(|c| match c {
                        '\t' => 4,
                        c if c.is_ascii() => 1,
                        _ => 2,
                    })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        grid = grid
            .min_w(width.max(100. + 7.4 * max_columns as f32))
            .shrink_by(0.);
        rail = rail.scroll_x();
    }
    rail.child(
        grid.children(
            rows.iter()
                .enumerate()
                .map(|(i, row)| line(t, s.review_wrap, row, i))
                .collect::<Vec<_>>(),
        ),
    )
}

fn patch_state<'a>(s: &'a Window, patch: &Patch) -> Vec<&'a str> {
    let Some(file) = s.vm.changes.iter().find(|file| file.path == patch.path) else {
        return vec![];
    };
    if file.status == "??" {
        return vec![s.label("Untracked", "未跟踪")];
    }
    [
        file.staged.then(|| s.label("Staged", "已暂存")),
        file.unstaged.then(|| s.label("Unstaged", "未暂存")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn patch_view(s: &Window, t: Tokens, patch: &Patch, width: f32) -> El {
    let rows = visible_diff(&patch.patch);
    let adds = rows.iter().filter(|r| r.kind == DiffKind::Add).count();
    let removes = rows.iter().filter(|r| r.kind == DiffKind::Del).count();
    let mut name = base_row()
        .key("review-diff-identity")
        .h(31.)
        .gap(5.)
        .child(identity(&patch.path, true, t));
    if adds > 0 {
        name = name.child(label(format!("+{adds}"), 12., 400., t.diff_positive));
    }
    if removes > 0 {
        name = name.child(label(format!("−{removes}"), 12., 400., t.danger));
    }
    let mut meta = base_row().key("review-diff-meta").h(29.).gap(8.);
    let state = patch_state(s, patch).join(" · ");
    if !state.is_empty() {
        meta = meta.child(label(state, 12., 400., t.muted).min_w(0.).truncate_fade());
    }
    if patch.truncated {
        meta = meta.child(
            label(
                s.label("Truncated preview", "预览已截断"),
                12.,
                400.,
                t.warning_fg,
            )
            .min_w(0.)
            .truncate_fade(),
        );
    }
    let wrap = s.label("Wrap lines", "长行换行");
    meta = meta.child(spacer()).child(
        action("review-wrap", wrap, t, |s, _| {
            s.review_wrap = !s.review_wrap
        })
        .shrink_by(0.)
        .fill(if s.review_wrap {
            t.selected
        } else {
            Color::TRANSPARENT
        })
        .child(label(wrap, 12., 400., t.muted)),
    );
    let header = if width >= 460. {
        base_row()
            .gap(12.)
            .child(name.grow(1.).min_w(0.))
            .child(meta.w(185.))
    } else {
        col().w_full().child(name).child(meta)
    };
    let body = if patch.binary {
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
            .child(
                label(
                    s.label(
                        "No displayable text diff for this file.",
                        "此文件没有可显示的文本差异。",
                    ),
                    12.,
                    400.,
                    t.muted,
                )
                .wrap(),
            )
    } else {
        diff_grid(s, t, &rows, width)
    };
    col()
        .key("review-diff")
        .w_full()
        .grow(1.)
        .min_h(145.)
        .child(separator(t))
        .child(header.key("review-diff-header").pl(12.).pr(8.))
        .child(separator(t))
        .child(body)
}

pub(super) fn view(s: &Window, t: Tokens, width: f32, height: f32) -> El {
    let toolbar = base_row()
        .key("changes-heading")
        .h(30.)
        .px(12.)
        .gap(8.)
        .child(workspace_glyph(&DIFF, 14., t.muted))
        .child(label(s.label("Changes", "更改"), 12., 500., t.muted))
        .child(spacer())
        .child(
            icon_button(
                "refresh-changes",
                s.label("Refresh changes", "刷新更改"),
                "refresh",
                t,
                |s, _| s.dispatch(Action::Changes),
            )
            .w(27.)
            .h(27.),
        );
    let mut body = col()
        .w_full()
        .key("workspace-content")
        .min_h((height - 79.).max(0.))
        .child(scope(s, t, width));
    if let Some(options) = file_options(s, t) {
        body = body.child(options);
    }
    if let Some(patch) = &s.vm.patch {
        body = body.child(patch_view(s, t, patch, width));
    }
    col()
        .w_full()
        .h_full()
        .fill(t.review_surface)
        .child(toolbar)
        .child(separator(t))
        .child(
            col()
                .key("workspace-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(body),
        )
}
