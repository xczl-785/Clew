use super::*;
fn context(s: &Window, t: Tokens) -> El {
    let c = &s.vm.conversation.context;
    let used = c["tokens"].as_u64();
    let max = c["input_capacity_tokens"].as_u64();
    match (used, max) {
        (Some(n), Some(m)) if m > 0 => {
            let start = -std::f32::consts::FRAC_PI_2;
            let amount = (n as f32 / m as f32).clamp(0., 1.) * std::f32::consts::TAU;
            let base = rune::Path::arc([8., 8.], 5.5, start, start + std::f32::consts::TAU);
            let active = rune::Path::arc([8., 8.], 5.5, start, start + amount);
            rune::canvas(
                rune::Shape::new()
                    .stroke_path(&base, 1., rune::LineCap::Round, t.rule)
                    .stroke_path(&active, 1.5, rune::LineCap::Round, t.ink),
            )
            .w(16.)
            .h(16.)
            .label(format!("{n}/{m}"))
        }
        _ => el(),
    }
}
/// The editor, control strip and anchored chooser do not resize one another.
pub(super) fn composer(s: &Window, t: Tokens, height: f32) -> El {
    let active = s.vm.conversation.turn.is_some();
    let ready = s.vm.repo.is_some() && s.pending.is_none();
    let has_text = !s.draft.text.trim().is_empty();
    let placeholder = if active {
        s.label("Steer this turn…", "添加本轮指示…")
    } else if s.vm.repo.is_some() {
        s.label("Describe a task to Clew…", "向 Clew 描述任务…")
    } else {
        s.label("Open a local project first…", "先打开一个本地项目…")
    };
    let current = value(&s.vm.conversation.model, &["name", "model"]);
    let model = if current.is_empty() {
        s.label("Default", "默认")
    } else {
        current
    };
    let mode = permission_mode(s);
    let permission = permission_label(s, mode);
    let mut toolbar = row()
        .key("composer-toolbar")
        .w_full()
        .min_h(32.)
        .gap(4.)
        .center_y()
        .child(chooser(
            "permission",
            permission,
            t,
            false,
            s.permissions_open,
            |s, _| {
                s.models_open = false;
                s.permissions_open = !s.permissions_open;
            },
        ))
        .child(spacer())
        .child(context(s, t))
        .child(chooser("model", model, t, true, s.models_open, |s, tx| {
            s.permissions_open = false;
            s.models_open = !s.models_open;
            if s.models_open {
                s.model_filter.replace_text("");
                tx.focus("composer-model-filter", false);
            }
        }));

    if active && !has_text {
        toolbar = toolbar.child(
            button_frame("stop", s.label("Stop", "停止"), t, |s, _| {
                s.dispatch(Action::Interrupt)
            })
            .w(32.)
            .h(32.)
            .shrink_by(0.)
            .px(0.)
            .radius(16.)
            .justify_center()
            .fill(t.action)
            .child(glyph("stop", 16., t.inverse)),
        );
    } else {
        toolbar = toolbar.child(
            button_frame("send", s.label("Send", "发送"), t, Window::send)
                .w(32.)
                .h(32.)
                .shrink_by(0.)
                .px(0.)
                .radius(16.)
                .justify_center()
                .fill(if has_text { t.action } else { t.hover })
                .child(glyph(
                    "send",
                    16.,
                    if has_text { t.inverse } else { t.native_quiet },
                ))
                .disabled(!ready || !has_text),
        );
    }

    col()
        .key("composer")
        .w_full()
        .max_w(760.)
        .pt(10.)
        .pb(8.)
        .px(12.)
        .gap(6.)
        .radius(22.)
        .fill(t.conversation)
        .border(1., t.dock_edge)
        .focus_ring_for("composer-input", 1., 0., t.edge)
        .child(
            text_input(&s.draft, font(15., 400.).lh(24.))
                .key("composer-input")
                .label(s.label("Message", "消息"))
                .placeholder(placeholder, t.native_quiet)
                .color(t.native_ink)
                .w_full()
                .min_h(34.)
                .max_h((height * 0.22).clamp(34., 140.))
                .px(8.)
                .py(4.)
                .indent_with_tab(false)
                .disabled(!ready)
                .on_edit(|s: &mut Window| &mut s.draft)
                .on_submit(Window::send),
        )
        .child(toolbar)
}

fn permission_mode(s: &Window) -> &str {
    value(
        &s.vm.conversation.mode,
        &["mode", "permission_mode", "permission"],
    )
}
fn permission_label(s: &Window, mode: &str) -> &'static str {
    match mode {
        "auto" => s.label("Auto", "自动"),
        "full_access" => s.label("Full Access", "完全访问"),
        _ => s.label("Ask when needed", "需要时询问"),
    }
}
fn chooser(
    key: &str,
    title: &str,
    t: Tokens,
    strong: bool,
    opened: bool,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    button_frame(key, title, t, click)
        .h(32.)
        .gap(4.)
        .max_w(if strong { 185. } else { 170. })
        .fill(if opened { t.hover } else { Color::TRANSPARENT })
        .child(
            label(
                title,
                13.,
                if strong { 500. } else { 400. },
                if strong { t.native_ink } else { t.native_quiet },
            )
            .min_w(0.)
            .truncate_fade(),
        )
        .child(glyph(
            if opened { "up" } else { "down" },
            10.,
            t.native_quiet,
        ))
}

pub(super) fn composer_popups(s: &Window, t: Tokens, dark: bool, layers: &mut Vec<El>) {
    use rune_kit_core::{Placement, Popover};
    let kit = t.kit(dark);
    if s.permissions_open {
        let active = permission_mode(s);
        let mut choices = col().w_full().gap(2.);
        for mode in ["ask", "auto", "full_access"] {
            let title = permission_label(s, mode);
            let selected = active == mode || (active.is_empty() && mode == "ask");
            choices = choices.child(choice(
                format!("permission:{mode}"),
                title,
                selected,
                t,
                move |s, tx| {
                    s.permissions_open = false;
                    s.dispatch(Action::SetPermission(mode));
                    tx.focus("composer-input", false);
                },
            ));
        }
        Popover::new("permission-choices")
            .anchor_key("permission")
            .open(true)
            .label(s.label("Permission mode", "权限模式"))
            .placement(Placement::TopStart)
            .gutter(5.)
            .width(304.)
            .padding(7.)
            .surface_fill(t.elevated)
            .backdrop_blur(0.)
            .on_close(|s: &mut Window| s.permissions_open = false)
            .child(choices)
            .build_overlay(&kit, layers);
    }
    if s.models_open {
        let current = value(&s.vm.conversation.model, &["name", "model"]);
        let q = s.model_filter.text.to_lowercase();
        let mut choices = col()
            .w_full()
            .min_h(0.)
            .max_h(326.)
            .gap(3.)
            .scroll(ScrollSpec::default());
        if let Some(profiles) = s.vm.settings["profiles"].as_array() {
            for p in profiles {
                let id = value(p, &["id", "profile"]).to_owned();
                let title = value(p, &["displayName", "name", "model", "id"]);
                if id.is_empty()
                    || !(title.to_lowercase().contains(&q) || id.to_lowercase().contains(&q))
                {
                    continue;
                }
                choices = choices.child(choice(
                    format!("profile:{id}"),
                    title,
                    current == title || current == value(p, &["model"]),
                    t,
                    move |s, tx| {
                        s.models_open = false;
                        s.dispatch(Action::SelectModel(id.clone()));
                        tx.focus("composer-input", false);
                    },
                ));
            }
        }
        let prompt = s.label("Search models", "搜索模型");
        let search = row()
            .w_full()
            .h(31.)
            .gap(7.)
            .px(6.)
            .center_y()
            .child(glyph("search", 14., t.native_quiet))
            .child(
                text_input(&s.model_filter, font(13., 400.))
                    .key("composer-model-filter")
                    .label(prompt)
                    .placeholder(prompt, t.native_quiet)
                    .color(t.native_ink)
                    .grow(1.)
                    .min_w(0.)
                    .on_edit(|s: &mut Window| &mut s.model_filter),
            );
        Popover::new("model-choices")
            .anchor_key("model")
            .open(true)
            .label(s.label("Select model", "选择模型"))
            .placement(Placement::TopEnd)
            .gutter(5.)
            .width(320.)
            .padding(7.)
            .surface_fill(t.elevated)
            .backdrop_blur(0.)
            .on_close(|s: &mut Window| s.models_open = false)
            .child(search)
            .child(el().w_full().h(1.).fill(t.rule))
            .child(choices)
            .build_overlay(&kit, layers);
    }
}

fn choice(
    key: String,
    title: &str,
    selected: bool,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    let control = button_frame(key, title, t, click)
        .w_full()
        .h(34.)
        .min_w(0.)
        .shrink_by(0.)
        .gap(8.)
        .fill(if selected {
            t.selected
        } else {
            Color::TRANSPARENT
        })
        .child(
            label(title, 13., 400., t.native_ink)
                .min_w(0.)
                .grow(1.)
                .truncate_fade(),
        );
    if selected {
        control.child(glyph("check", 16., t.native_ink))
    } else {
        control
    }
}
