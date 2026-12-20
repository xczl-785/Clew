use super::*;
fn approval_target(s: &Window, a: &Value, arguments: &Value) -> String {
    let summary = |text: &str| {
        let mut visible = text
            .chars()
            .take(200)
            .map(|ch| {
                if ch.is_control()
                    || ('\u{202a}'..='\u{202e}').contains(&ch)
                    || ('\u{2066}'..='\u{2069}').contains(&ch)
                {
                    '�'
                } else {
                    ch
                }
            })
            .collect::<String>();
        if text.chars().take(201).count() > 200 {
            visible.push('…');
        }
        visible
    };
    if a["tool"] == "apply_patch"
        && let Some(patch) = arguments["patch"].as_str()
    {
        let mut paths = std::collections::BTreeSet::new();
        let mut first = None;
        for line in patch.lines() {
            for prefix in [
                "*** Add File: ",
                "*** Delete File: ",
                "*** Update File: ",
                "*** Move to: ",
            ] {
                if let Some(path) = line.strip_prefix(prefix) {
                    paths.insert(path);
                    first.get_or_insert(path);
                }
            }
        }
        if let Some(path) = first {
            let others = paths.len() - 1;
            let rest = match (s.cn(), others) {
                (_, 0) => String::new(),
                (true, _) => format!("，另 {others} 个目标"),
                (false, 1) => ", plus 1 other target".to_owned(),
                (false, _) => format!(", plus {others} other targets"),
            };
            return format!("{}{}{rest}", s.label("Change ", "改动 "), summary(path));
        }
    }
    if let Some(path) = arguments["path"].as_str().filter(|p| !p.is_empty()) {
        return summary(path);
    }
    let command = arguments
        .get("command")
        .or_else(|| arguments.get("cmd"))
        .unwrap_or(&Value::Null);
    let text = command
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            command
                .as_array()
                .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .map(|a| a.join(" "))
        })
        .unwrap_or_default();
    if !text.is_empty() {
        return format!("{}{}", s.label("Command: ", "命令："), summary(&text));
    }
    s.label("Allow this operation?", "允许这次操作？").into()
}
pub(super) fn approval_card(s: &Window, id: u64, a: &Value, t: Tokens) -> El {
    let tool = value(a, &["tool"]);
    let reason = value(a, &["reason"]);
    let parsed = a["arguments"]
        .as_str()
        .and_then(|v| serde_json::from_str(v).ok());
    let args = parsed.as_ref().unwrap_or(&a["arguments"]);
    let scope = &a["scope"]; // Runtime host scope, never model-supplied arguments.
    let amber = t.warning_fg;
    let details = s.approval_details.contains(&id);
    let mut body = col()
        .w_full()
        .gap(5.)
        .child(
            row()
                .w_full()
                .gap(8.)
                .items_start()
                .child(
                    row()
                        .w(24.)
                        .h(24.)
                        .radius(6.)
                        .fill(t.warning)
                        .center_y()
                        .justify_center()
                        .child(glyph("lock", 16., amber)),
                )
                .child(
                    label(approval_target(s, a, args), 14., 600., t.native_ink)
                        .font(font(14., 600.).lh(24.))
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                )
                .child(label(s.label("Awaiting approval", "待审批"), 12., 400., amber).mt(3.)),
        )
        .child(
            row()
                .pl(32.)
                .gap(4.)
                .child(label(s.label("Tool: ", "工具："), 12., 400., t.muted))
                .child(label(tool, 12., 400., t.native_ink).font(rune::TextStyle {
                    family: rune::Family::Mono,
                    ..font(12., 400.)
                })),
        );
    let mut rights = Vec::new();
    if scope["unrestricted"] == true {
        rights.push(
            s.label("Unrestricted execution requested", "请求不受限执行")
                .to_owned(),
        );
    }
    if scope["network"] == true {
        rights.push(
            s.label("Network access requested", "请求网络访问")
                .to_owned(),
        );
    }
    if let Some(paths) = scope["readwrite"].as_array().filter(|v| !v.is_empty()) {
        let count = paths.iter().filter(|p| p.is_string()).count();
        rights.push(if s.cn() {
            format!("本次请求可读写 {count} 个路径")
        } else {
            format!(
                "Read/write access requested for {count} {}",
                if count == 1 { "path" } else { "paths" }
            )
        });
    }
    let mut scope_badges = row().w_full().gap(8.);
    for right in rights {
        scope_badges = scope_badges.child(
            row()
                .px(6.)
                .py(1.)
                .radius(5.)
                .fill(t.warning)
                .child(label(right, 12., 400., t.native_ink).wrap()),
        );
    }
    body = body.child(scope_badges);
    if !reason.is_empty() {
        body = body.child(
            label(
                format!("{}{reason}", s.label("Reason: ", "原因：")),
                12.,
                400.,
                t.muted,
            )
            .wrap(),
        );
    }
    let details_label = s.label("Operation details", "操作详情");
    body = body.child(
        button_frame(
            format!("approval:{id}:details"),
            details_label,
            t,
            move |s, _| {
                if !s.approval_details.remove(&id) {
                    s.approval_details.insert(id);
                }
            },
        )
        .h(28.)
        .px(0.)
        .child(glyph(if details { "down" } else { "right" }, 12., t.muted))
        .child(label(details_label, 12., 400., t.muted)),
    );
    if details {
        let mut evidence = col()
            .w_full()
            .max_h(240.)
            .gap(8.)
            .padding(8.)
            .radius(7.)
            .fill(t.conversation)
            .scroll(ScrollSpec::default());
        for (name, data) in [
            (s.label("Host permission scope", "宿主权限范围"), scope),
            (s.label("Arguments", "操作参数"), args),
            (
                s.label("Additional permissions", "额外权限"),
                &a["additional_permissions"],
            ),
            (
                s.label("Command policy", "命令策略"),
                &a["command_policy_reason"],
            ),
        ] {
            if !data.is_null() && data != &Value::Bool(false) {
                let safely_escaped = serde_json::to_string_pretty(data)
                    .unwrap_or_default()
                    .chars()
                    .flat_map(|ch| match ch {
                        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                            format!("\\u{:04x}", u32::from(ch))
                                .chars()
                                .collect::<Vec<_>>()
                        }
                        _ => vec![ch],
                    })
                    .collect::<String>();
                evidence = evidence
                    .child(label(name, 12., 600., t.muted))
                    .child(label(safely_escaped, 12., 400., t.ink).wrap());
            }
        }
        body = body.child(evidence);
    }
    let mut choices = row().w_full().gap(8.);
    for (decision, title) in [
        ("once", s.label("Allow once", "允许一次")),
        ("deny", s.label("Deny", "拒绝")),
        ("abort", s.label("End turn", "结束本轮")),
    ] {
        choices = choices.child(
            button(
                format!("approval:{id}:{decision}"),
                title,
                t,
                move |s, _| s.dispatch(Action::Approve(id, decision)),
            )
            .h(32.)
            .w(if decision == "once" {
                94.
            } else if decision == "deny" {
                58.
            } else {
                78.
            })
            .justify_center()
            .border(
                1.,
                if decision == "abort" {
                    Color::TRANSPARENT
                } else {
                    t.edge
                },
            ),
        );
    }
    row()
        .key(format!("approval:{id}"))
        .w_full()
        .max_w(760.)
        .radius(12.)
        .border(1., t.warning_edge)
        .clip_rounded(12.)
        .fill(t.surface)
        .child(el().w(3.).h_full().shrink_by(0.).fill(amber))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .px(12.)
                .py(8.)
                .gap(4.)
                .child(body)
                .child(el().w_full().h(1.).fill(t.rule))
                .child(choices),
        )
}
