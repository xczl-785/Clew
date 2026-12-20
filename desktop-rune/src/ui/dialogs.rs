use super::*;
pub(super) fn search_dialog(s: &Window, t: Tokens, dark: bool, layers: &mut Vec<El>) {
    if !s.searching {
        return;
    }
    let prompt = s.label("Title or original question", "标题或最初提问");
    let mut results = col().w_full().gap(2.).min_h(0.).max_h(370.);
    if s.search_sent.as_deref() == Some(&s.search.text.to_string()) {
        for entry in &s.vm.search_results {
            let id = value(entry, &["id"]).to_owned();
            let project = value(entry, &["project"]).to_owned();
            let repo = project.clone();
            let title = value(entry, &["title", "firstPrompt", "id"]);
            let mut row = col()
                .w_full()
                .px(9.)
                .py(6.)
                .gap(2.)
                .radius(7.)
                .hover(t.hover)
                .key(format!("search:{project}:{id}"))
                .role("button")
                .label(title)
                .focusable(true)
                .focus_ring(2., -2., t.focus)
                .on_press(move |s: &mut Window, _: &mut Tx| {
                    s.searching = false;
                    s.dispatch(Action::OpenSearch(repo.clone(), id.clone()));
                })
                .child(
                    label(title, 14., 550., t.native_ink)
                        .font(font(14., 550.).lh(19.))
                        .wrap(),
                )
                .child(
                    label(
                        format!(
                            "{}{}",
                            basename(&project),
                            if entry["archived"] == true {
                                s.label(" · Archived", " · 已归档")
                            } else {
                                ""
                            }
                        ),
                        12.,
                        400.,
                        t.native_quiet,
                    )
                    .font(font(12., 400.).lh(16.))
                    .wrap(),
                );
            let extra = value(entry, &["firstPrompt"]);
            if !extra.is_empty() {
                row = row.child(label(extra, 12., 400., t.muted).truncate_fade());
            }
            results = results.child(row);
        }
    }
    let status = if s.vm.search_busy || s.search_sent.as_ref() != Some(&s.search.text.to_string()) {
        s.label("Searching local conversations…", "正在查找本机会话…")
    } else if s.vm.search_incomplete {
        s.label(
            "Some records could not be fully checked; results are incomplete. Reopen to retry.",
            "部分记录无法完整检查；以上不是完整结果。可重开此窗口重试。",
        )
    } else if s.vm.search_results.is_empty() {
        s.label("No matching conversations.", "没有匹配的会话。")
    } else {
        s.label("All registered projects checked.", "已检查所有已登记项目。")
    };
    let body = col()
        .w_full()
        .pt(12.)
        .pb(16.)
        .px(24.)
        .gap(9.)
        .child(
            row()
                .w_full()
                .h(35.)
                .center_y()
                .px(10.)
                .gap(8.)
                .radius(7.)
                .border(1., t.edge)
                .focus_within_ring(2., 1., t.focus)
                .child(glyph("search", 16., t.native_quiet))
                .child(
                    text_input(&s.search, font(13., 400.))
                        .key("session-search-input")
                        .label(prompt)
                        .placeholder(prompt, t.muted)
                        .color(t.ink)
                        .grow(1.)
                        .h(30.)
                        .on_edit(|s: &mut Window| &mut s.search),
                ),
        )
        .child(results.scroll(ScrollSpec::default()))
        .child(label(status, 12., 400., t.muted).wrap());
    let mut kit = t.kit(dark);
    kit.c.layer_01 = t.canvas;
    Dialog::new("session-search", s.label("Find conversations","查找会话"))
        .open(true).width(510.).fit().click_outside(true)
        .description(s.label("Search registered local projects by saved title or original question, including archives. Later messages are not searched.",
            "在已登记的本机项目中按真实标题或最初提问查找，包含归档。不搜索后续正文。"))
        .on_close(|s: &mut Window| s.searching = false).child(body)
        .build(&kit, layers);
}
pub(super) fn inline_edit(s: &Window, t: Tokens) -> El {
    let active = s.vm.conversation.turn.is_some();
    let pending = s.pending.is_some();
    let name = s.label("Edit sent message", "编辑已发送消息");
    let mut footer = row().w_full().gap(4.).center_y();
    if pending {
        footer = footer.child(label(
            s.label("Waiting for the edit to be confirmed…", "等待确认提交…"),
            11.,
            400.,
            t.muted,
        ));
    } else if active {
        footer = footer.child(label(s.label("Confirming stops the current task and resends the message. Project files are not rolled back.",
            "确认会停止当前任务并重新发送，不会回滚项目文件。"),11.,400.,t.muted).wrap());
    }
    let actions = footer
        .child(spacer())
        .child(
            icon_button(
                "cancel-edit",
                s.label("Cancel edit", "取消编辑"),
                "close",
                t,
                |s, _| s.edit = None,
            )
            .w(26.)
            .h(26.)
            .disabled(pending),
        )
        .child(
            icon_button(
                "submit-edit",
                if active {
                    s.label("Stop and resend", "停止并重新发送")
                } else {
                    s.label("Edit and resend", "修改并重新发送")
                },
                "check",
                t,
                Window::submit_edit,
            )
            .w(26.)
            .h(26.)
            .disabled(pending || s.edit_draft.text.is_empty()),
        );
    col()
        .key("edit-inline")
        .w_full()
        .max_w(532.)
        .px(10.)
        .py(8.)
        .gap(3.)
        .radius(14.)
        .fill(t.message)
        .child(
            text_input(&s.edit_draft, font(14., 400.))
                .key("edit-sent-input")
                .label(name)
                .fill(t.surface)
                .radius(7.)
                .border(1., t.rule)
                .color(t.ink)
                .px(7.)
                .py(6.)
                .focus_ring(2., 0., t.focus)
                .w_full()
                .min_h(54.)
                .max_h(220.)
                .disabled(pending)
                .return_inserts_newline(true)
                .on_edit(|s: &mut Window| &mut s.edit_draft)
                .on_submit(Window::submit_edit),
        )
        .child(actions)
}
pub(super) fn children_dialog(s: &Window, t: Tokens, dark: bool, layers: &mut Vec<El>) {
    if !s.child_list_open {
        return;
    }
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
            content = content.child(
                button_frame(format!("child:{i}"), title, t, move |s, _| {
                    s.dispatch(Action::Child(id.clone()));
                })
                .w_full()
                .child(label(title, 13., 400., t.ink).wrap()),
            );
        }
    }
    Dialog::new("child-records-dialog", s.label("Subagents", "子代理"))
        .open(true)
        .width(610.)
        .fit()
        .on_close(|s: &mut Window| s.child_list_open = false)
        .child(
            col()
                .min_h(0.)
                .max_h(460.)
                .scroll(ScrollSpec::default())
                .child(content),
        )
        .build(&t.kit(dark), layers);
}
