use super::*;
pub(super) fn glyph(name: &str, size: f32, ink: Color) -> El {
    macro_rules! static_icon {
        ($name:ident, $path:literal) => {{
            static $name: rune::Icon = rune::Icon {
                name: stringify!($name), view: 24.,
                body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#)
            };
            &$name
        }}
    }
    let icon = match name {
        "compose" => static_icon!(
            COMPOSE,
            "M12 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6M10 14l1-4 8-8 3 3-8 8z"
        ),
        "folder" => static_icon!(
            FOLDER,
            "M3 7V5a1 1 0 0 1 1-1h6l2 3h8a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"
        ),
        "search" => static_icon!(
            SEARCH,
            "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0Zm-1 5.5 5 5"
        ),
        "send" => static_icon!(SEND, "M12 19V5m-6 6 6-6 6 6"),
        "refresh" => static_icon!(REFRESH, "M20 9a8 8 0 1 0 .2 6M20 4v5h-5"),
        "copy" => static_icon!(COPY, "M8 8h12v12H8zM16 8V4H4v12h4"),
        "workspace" => static_icon!(
            WORKSPACE,
            "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3Zm9 0v16"
        ),
        "branch" => static_icon!(
            BRANCH,
            "M6 7v10m0-3c7 0 11-1 11-5M8 5a2 2 0 1 1-4 0 2 2 0 0 1 4 0Zm0 14a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM19 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z"
        ),
        "side" => static_icon!(
            SIDE,
            "M3 6a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Zm6-2v16"
        ),
        "plus" => static_icon!(PLUS, "M12 5v14M5 12h14"),
        "lock" => static_icon!(LOCK, "M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3"),
        "pencil" => static_icon!(PENCIL, "m4 15-1 6 6-1L21 8l-5-5L4 15Zm9-9 5 5"),
        "close" => static_icon!(CLOSE, "m6 6 12 12M18 6 6 18"),
        "check" => static_icon!(CHECK, "m4 12 5 5 11-11"),
        "stop" => static_icon!(
            STOP,
            "M6 8a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2Z"
        ),
        "right" => static_icon!(RIGHT, "m10 6 6 6-6 6"),
        "up" => static_icon!(UP, "m7 14 5-5 5 5"),
        "approval" => static_icon!(APPROVAL, "m12 3 9 9-9 9-9-9Z M12 8v5m0 3v.5"),
        "expand" => static_icon!(EXPAND, "M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5"),
        "diff" => static_icon!(DIFF, "M3 4h18v16H3zM14 4v16M6 10h5m-2.5-2.5v5M16 11h3"),
        "down" => static_icon!(DOWN, "m7 10 5 5 5-5"),
        _ => return el(),
    };
    rune::icon(icon, size)
        .color(ink)
        .shrink_by(0.)
        .a11y_hidden()
}
pub(super) fn button_frame(
    key: impl Into<String>,
    name: impl Into<String>,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(name.into())
        .focusable(true)
        .focus_ring(2., 2., t.focus)
        .h(30.)
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(7.)
        .hover(t.hover)
        .press(t.selected)
        .on_press(click)
}
pub(super) fn icon_button(
    key: impl Into<String>,
    name: &str,
    icon: &str,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    button_frame(key, name, t, click)
        .w(32.)
        .h(32.)
        .px(0.)
        .justify_center()
        .child(glyph(icon, 16., t.icon))
}
pub(super) fn button(
    key: impl Into<String>,
    name: impl Into<String>,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    let name = name.into();
    button_frame(key, &name, t, click)
        .child(label(name, 13., 500., t.ink).truncate_fade().a11y_hidden())
}
