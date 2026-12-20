use super::*;
use super::{changes, files};
use rune::{Icon, icon};

macro_rules! workspace_icon {
    ($visibility:vis $name:ident, $body:literal) => {
        $visibility static $name: Icon = Icon {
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
    pub(super) FOLDER,
    r#"<path d="M3 7V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>"#
);
workspace_icon!(
    pub(super) OPEN_FOLDER,
    r#"<path d="M3 18V5a1 1 0 0 1 1-1h6l2 3h7a1 1 0 0 1 1 1v3M3 18l2.3-6.3a1 1 0 0 1 .9-.7h14.4a1 1 0 0 1 1 1.4l-2.2 6a2 2 0 0 1-1.9 1.6H5a2 2 0 0 1-2-2Z"/>"#
);
workspace_icon!(pub(super) FILE, r#"<path d="M6 3h8l5 5v13H6zM14 3v6h5"/>"#);
workspace_icon!(
    pub(super) DIFF,
    r#"<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M14 4v16M6 10h5M8.5 7.5v5M16 11h3"/>"#
);
workspace_icon!(
    pub(super) SEARCH,
    r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 5 5"/>"#
);
workspace_icon!(PLUS, r#"<path d="M12 5v14M5 12h14"/>"#);
workspace_icon!(CLOSE, r#"<path d="m6 6 12 12M18 6 6 18"/>"#);
workspace_icon!(pub(super) DOWN, r#"<path d="m7 10 5 5 5-5"/>"#);
workspace_icon!(pub(super) RIGHT, r#"<path d="m10 6 6 6-6 6"/>"#);
workspace_icon!(
    pub(super) BRANCH,
    r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="7" r="2"/><path d="M6 7v10m0-3c7 0 12-2 12-5"/>"#
);

pub(super) fn separator(t: Tokens) -> El {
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

pub(super) fn workspace_glyph(i: &'static Icon, pt: f32, color: Color) -> El {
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
            .child(workspace_glyph(symbol, 14., t.ink))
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
            .child(workspace_glyph(&CLOSE, 14., t.muted)),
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
        .child(workspace_glyph(image, 16., t.muted))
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

pub(super) fn workspace(s: &Window, t: Tokens, width: f32, height: f32) -> El {
    let mut tabs = row()
        .key("workspace-tabs-strip")
        .min_w(0.)
        .grow(1.)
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
        .child(workspace_glyph(&PLUS, 15., t.muted)),
    );
    let tabs = row()
        .key("workspace-tabs")
        .w_full()
        .h(47.)
        .center_y()
        .pr(9.)
        .gap(3.)
        .child(tabs.scroll_x())
        .child(
            super::icon_button(
                "workspace-expand",
                if s.workspace_expanded {
                    s.label("Restore right workspace", "还原右侧工作区")
                } else {
                    s.label("Expand right workspace", "展开右侧工作区")
                },
                "expand",
                t,
                |s, _| s.workspace_expanded = !s.workspace_expanded,
            )
            .w(27.),
        )
        .child(
            super::icon_button(
                "toggle-workspace",
                s.label("Hide right workspace", "隐藏右侧工作区"),
                "workspace",
                t,
                |s, _| s.workspace_hidden = true,
            )
            .w(27.),
        );
    let content = if s.workspace_new_tab_active {
        new_tab(s, t).key("workspace-home-page")
    } else {
        match s.pane {
            Pane::Files => files::view(s, t).key("workspace-files-page"),
            Pane::Review => changes::view(s, t, width, height).key("workspace-changes-page"),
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
    use crate::ui::diff::{DiffKind, visible_diff};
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
