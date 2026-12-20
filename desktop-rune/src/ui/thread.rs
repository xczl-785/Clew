use super::*;
fn markdown(
    body: impl Into<String>,
    t: Tokens,
    dark: bool,
    streaming: bool,
    s: &Window,
    mark: Option<&[std::ops::Range<usize>]>,
) -> El {
    let fallback = s.label("Code", "代码");
    let copy_label = s.label("Copy shown code", "复制所示代码");
    let card_background = if dark { rgb("#272c35") } else { rgb("#f0f3f7") };
    let mut kit = t.kit(dark);
    kit.c.bg_deep = card_background;
    Markdown::new(body.into())
        .highlights(mark.into_iter().map(|ranges| {
            (
                ranges,
                rune_kit_core::markdown::Highlight::new()
                    .bg(t.warning_edge)
                    .fg(t.native_ink)
                    .radius(0.)
                    .pad(0.),
            )
        }))
        .style(
            MarkdownStyle::neutral(dark)
                .text(t.native_ink)
                .body_font(font(14., 400.).lh(22.))
                .heading_font(1, font(16., 600.).lh(24.))
                .heading_font(2, font(16., 600.).lh(24.))
                .heading_font(3, font(16., 600.).lh(24.))
                .heading_font(4, font(16., 600.).lh(24.))
                .code_block_padding(13., 11.)
                .code_block(card_background, t.rule)
                .code_block_radius(0.),
        )
        .streaming(streaming)
        .selectable(true)
        .wrap_code(true)
        .code_frame(move |card, frame| {
            let code = frame.source.to_owned();
            let language = frame
                .language
                .unwrap_or(fallback)
                .chars()
                .take(48)
                .collect::<String>();
            let mut head = row()
                .w_full()
                .h(28.)
                .px(10.)
                .gap(8.)
                .center_y()
                .fill(t.surface)
                .child(
                    label(language, 12., 400., t.native_quiet).font(rune::TextStyle {
                        family: rune::Family::Mono,
                        ..font(12., 400.)
                    }),
                )
                .child(spacer());
            if !frame.open {
                head = head.child(
                    row()
                        .key(format!("copy-code-{}", frame.index))
                        .role("button")
                        .label(copy_label)
                        .focusable(true)
                        .h(22.)
                        .center_y()
                        .gap(4.)
                        .px(4.)
                        .hover(t.hover)
                        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(code.clone()))
                        .child(glyph("copy", 12., t.muted))
                        .child(label(copy_label, 11., 400., t.muted)),
                );
            }
            col()
                .w_full()
                .radius(8.)
                .clip_rounded(8.)
                .border(1., t.rule)
                .fill(card_background)
                .child(head)
                .child(el().w_full().h(1.).fill(t.rule))
                .child(card)
        })
        .build(&kit)
}
fn transcript_row(v: &Value, s: &Window, t: Tokens, dark: bool, width: f32, index: usize) -> El {
    let cn = s.cn();
    let mark = s.find.mark(index);
    let body = value(v, &["text", "content", "toolName", "tool", "name"]);
    let kind = value(v, &["kind"]);
    let anchor = v.get("editInput").cloned();
    match kind {
        "user" => {
            let lane = col().w_full().items_end().hover_group();
            if anchor.is_some() && s.edit.as_ref() == anchor.as_ref() {
                return lane.child(inline_edit(s, t));
            }
            let bubble = col()
                .key("user-message-bubble")
                .max_w(width * 0.78)
                .px(16.)
                .py(10.)
                .radius(18.)
                .fill(t.hover)
                .child(
                    label(body, 14., 400., t.native_ink)
                        .key("user-message-body")
                        .font(font(14., 400.).lh(22.))
                        .text_highlights(
                            mark.into_iter()
                                .flatten()
                                .map(|range| t.kit(dark).find_highlight(range.clone(), true)),
                        )
                        .wrap(),
                );
            let text = body.to_owned();
            let mut actions = row().h(24.).center_y().child(
                icon_button(
                    "copy-message",
                    s.label("Copy message", "复制消息"),
                    "copy",
                    t,
                    move |_, tx| tx.copy(text.clone()),
                )
                .w(24.)
                .h(24.),
            );
            if let Some(anchor) = anchor {
                let content = body.to_owned();
                actions = actions.child(
                    icon_button(
                        "edit-message",
                        s.label("Edit sent message", "编辑已发送消息"),
                        "pencil",
                        t,
                        move |s, tx| {
                            s.edit = Some(anchor.clone());
                            s.edit_draft.replace_text(&content);
                            tx.focus("edit-sent-input", false);
                        },
                    )
                    .w(26.)
                    .h(26.),
                );
            }
            lane.child(bubble).child(actions.group_opacity(0., 1.))
        }

        "assistant" => {
            let mut reply = col().w_full().gap(8.);
            if let Some(ms) = v["elapsedMs"].as_u64() {
                let seconds = ms / 1000;
                let elapsed = match (cn, seconds) {
                    (true, 0) => "耗时不足 1 秒".to_owned(),
                    (false, 0) => "Completed in under 1s".to_owned(),
                    (true, 1..=59) => format!("耗时 {seconds} 秒"),
                    (false, 1..=59) => format!("Completed in {seconds}s"),
                    (true, _) => format!("耗时 {} 分 {} 秒", seconds / 60, seconds % 60),
                    (false, _) => format!("Completed in {}m {}s", seconds / 60, seconds % 60),
                };
                reply = reply.child(
                    row()
                        .key("assistant-completion-divider")
                        .w_full()
                        .h(20.)
                        .center_y()
                        .gap(12.)
                        .child(label(elapsed, 12., 400., t.muted))
                        .child(el().h(1.).grow(1.).fill(t.rule)),
                );
            }
            let mut controls = row().h(24.).center_y();
            let copy = body.to_owned();
            controls = controls.child(
                icon_button(
                    "copy-reply",
                    s.label("Copy message", "复制消息"),
                    "copy",
                    t,
                    move |_, tx| tx.copy(copy.clone()),
                )
                .w(24.)
                .h(24.),
            );
            if let Some(cutoff) = v["forkCutoff"].as_u64().filter(|cutoff| *cutoff > 0) {
                controls = controls.child(
                    icon_button(
                        "fork",
                        s.label("Fork from this response", "从此回复分叉"),
                        "branch",
                        t,
                        move |s, _| s.dispatch(Action::MakeFork(Some(cutoff))),
                    )
                    .w(24.)
                    .h(24.)
                    .disabled(s.vm.conversation.turn.is_some() || s.pending.is_some()),
                );
            }
            reply
                .child(markdown(body, t, dark, false, s, mark).key("assistant-content"))
                .child(controls.group_opacity(0., 1.))
                .hover_group()
        }
        "subagent_feedback" => {
            let decoded = serde_json::from_str::<Value>(body).ok();
            let content = decoded
                .as_ref()
                .and_then(|v| v["content"].as_str())
                .unwrap_or(body);
            let kind = v["feedback"]
                .as_str()
                .or_else(|| decoded.as_ref().and_then(|v| v["status"].as_str()))
                .unwrap_or("");
            let status = match kind {
                "completed" => s.label("Completed", "已完成"),
                "failed" => s.label("Failed", "失败"),
                "cancelled" => s.label("Stopped", "已停止"),
                _ => "",
            };
            let id = value(v, &["id"]).to_owned();
            let open = s.expanded_feedback.contains(&id);
            let name = s.label("Subagent message", "子代理消息");
            let mut card = col().w_full().gap(4.).child(
                button_frame(format!("child-feedback:{id}"), name, t, move |s, _| {
                    if !s.expanded_feedback.remove(&id) {
                        s.expanded_feedback.insert(id.clone());
                    }
                })
                .h(27.)
                .px(3.)
                .child(glyph(if open { "down" } else { "right" }, 12., t.muted))
                .child(label(name, 13., 500., t.muted))
                .child(label(
                    status,
                    11.,
                    400.,
                    if kind == "failed" { t.danger } else { t.muted },
                )),
            );
            if open {
                card = card.child(
                    row()
                        .w_full()
                        .ml(12.)
                        .gap(10.)
                        .child(el().w(1.).h_full().fill(t.rule))
                        .child(if matches!(kind, "completed" | "message") {
                            markdown(content, t, dark, false, s, None)
                        } else {
                            label(content, 13., 400., t.ink).wrap()
                        }),
                );
            }
            card
        }
        "tool" | "tool_call" | "tool_output" | "status" => {
            let activity = value(v, &["activity"]);
            let waiting = v
                .get("call")
                .filter(|value| !value.is_null())
                .is_some_and(|call| {
                    s.vm.conversation.approval.values().any(|approval| {
                        approval
                            .get("call")
                            .is_some_and(|candidate| candidate == call)
                    })
                });
            let state = match activity {
                _ if waiting => s.label("Awaiting approval", "等待审批"),
                "tool_started" => {
                    if cn {
                        "运行中"
                    } else {
                        "Running"
                    }
                }
                "tool_finished" => {
                    if cn {
                        "已完成"
                    } else {
                        "Completed"
                    }
                }
                "tool_rejected" => {
                    if cn {
                        "已拒绝"
                    } else {
                        "Denied"
                    }
                }
                "tool_aborted" => {
                    if cn {
                        "已停止"
                    } else {
                        "Stopped"
                    }
                }
                _ => s.label("Queued", "已排队"),
            };
            let name = match body {
                "apply_patch" => s.label("Edit files", "编辑文件"),
                "read_file" => s.label("Read file", "读取文件"),
                "shell" | "exec" => s.label("Run command", "运行命令"),
                _ => body,
            };
            let mut activity = row()
                .w_full()
                .min_h(28.)
                .gap(6.)
                .center_y()
                .child(glyph("right", 12., t.native_quiet))
                .child(label(name, 13., 400., t.native_quiet).truncate_fade());
            if name != body {
                activity = activity.child(label(body, 10., 400., t.native_quiet).truncate_fade());
            }
            activity
                .child(spacer())
                .child(label(state, 11., 400., t.native_quiet))
        }
        _ => label(body, 13., 400., t.muted).wrap(),
    }
}
fn has_live_tail(s: &Window) -> bool {
    !s.vm.conversation.preview.is_empty()
}
fn transcript_tail(s: &Window, t: Tokens, dark: bool) -> El {
    let mut tail = col().w_full().gap(8.);
    if !s.vm.conversation.preview.is_empty() {
        tail = tail.child(col().w_full().max_w(760.).pb(10.).child(markdown(
            s.vm.conversation.preview.clone(),
            t,
            dark,
            true,
            s,
            None,
        )));
    }
    tail
}
pub(super) fn conversation(s: &Window, t: Tokens, dark: bool, viewport: (f32, f32)) -> El {
    let title =
        s.vm.threads
            .iter()
            .find(|v| v["id"].as_str() == s.vm.thread.as_deref())
            .map(|v| value(v, &["title", "initialInput"]))
            .filter(|title| !title.trim().is_empty())
            .or_else(|| {
                s.vm.conversation
                    .rows
                    .iter()
                    .find(|row| row["kind"] == "user")
                    .map(|row| value(row, &["text", "content"]))
            })
            .and_then(|title| title.lines().find(|line| !line.trim().is_empty()))
            .unwrap_or_else(|| s.label("New conversation", "新对话"));
    let mut header = row()
        .key("conversation-header")
        .w_full()
        .h(48.)
        .px(16.)
        .center_y()
        .gap(8.);
    if s.vm.thread.is_some() {
        header = header.child(glyph("folder", 16., t.muted));
    }
    header = header.child(
        label(title, 14., 600., t.ink)
            .font(font(14., 600.).lh(20.))
            .min_w(0.)
            .max_w(420.)
            .truncate_middle(),
    );
    if viewport.0 > 630.
        && let Some(repo) = s.vm.repo.as_deref()
    {
        header = header.child(el().w(1.).h(14.).fill(t.rule)).child(label(
            basename(repo),
            12.,
            400.,
            t.muted,
        ));
    }
    header = header.child(spacer());
    if !s.vm.conversation.rows.is_empty() {
        header = header.child(
            icon_button(
                "thread-find-toggle",
                s.label("Find in conversation", "在当前对话查找"),
                "search",
                t,
                find::toggle,
            )
            .fill(if s.find.open {
                t.selected
            } else {
                Color::TRANSPARENT
            }),
        );
    }
    if s.vm.thread.is_some() {
        header = header.child(
            icon_button(
                "subagent-records",
                s.label("Subagent records", "子代理记录"),
                "branch",
                t,
                |s, _| {
                    s.child_list_open = !s.child_list_open;
                    if s.child_list_open {
                        s.dispatch(Action::Children);
                    }
                },
            )
            .label(s.label("Subagent records", "子代理记录")),
        );
    }
    header = header.child(
        icon_button(
            "review-toggle",
            s.label("Show changes", "查看差异"),
            "diff",
            t,
            |s, _| {
                if !s.workspace_hidden && s.pane == Pane::Review && !s.workspace_new_tab_active {
                    s.workspace_hidden = true;
                } else {
                    s.workspace_hidden = false;
                    s.workspace_review_open = true;
                    s.workspace_new_tab_active = false;
                    s.pane = Pane::Review;
                    s.dispatch(Action::Changes);
                }
            },
        )
        .disabled(s.vm.repo.is_none())
        .fill(
            if !s.workspace_hidden && s.pane == Pane::Review && !s.workspace_new_tab_active {
                t.selected
            } else {
                Color::TRANSPARENT
            },
        ),
    );
    if s.workspace_hidden && s.vm.repo.is_some() {
        header = header.child(icon_button(
            "toggle-workspace",
            s.label("Open right workspace", "打开右侧工作区"),
            "workspace",
            t,
            |s, _| s.workspace_hidden = false,
        ));
    }
    let mut area = col()
        .key("conversation")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(t.conversation)
        .child(header)
        .child(el().w_full().h(1.).fill(t.rule));
    if s.find.open {
        area = area
            .child(find::bar(s, t))
            .child(el().w_full().h(1.).fill(t.rule));
    }
    let gutter = if viewport.0 < 500. { 12. } else { 24. };
    let reading = (viewport.0 - 2. * gutter - 20.).clamp(0., 760.);
    let timeline = col()
        .key("transcript-rows")
        .growth(rune::GrowthSpec::default())
        .virtual_rows_version((s.vm.thread.as_deref(), s.vm.conversation.history_revision))
        .w_full()
        .max_w(760.)
        .gap(12.)
        .px(1.)
        .pt(31.)
        .pb(20.)
        .virtual_rows(
            s.vm.conversation.rows.len() + usize::from(has_live_tail(s)),
            52.,
            |s: &Window, i| {
                let parent = s.vm.thread.as_deref().unwrap_or("new");
                if i < s.vm.conversation.rows.len() {
                    format!("{parent}:{i}").into()
                } else {
                    format!("{parent}:live").into()
                }
            },
            move |s: &Window, i| {
                s.vm.conversation.rows.get(i).map_or_else(
                    || transcript_tail(s, t, dark),
                    |row| transcript_row(row, s, t, dark, reading, i),
                )
            },
        );
    let transcript = col()
        .key("transcript")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(gutter + 10.)
        .items_center()
        .scroll(ScrollSpec::stick_bottom())
        .child(timeline);
    area = area.child(transcript);
    if !s.vm.error.is_empty() {
        area = area.child(
            row()
                .key("error")
                .w_full()
                .px(20.)
                .child(label(&s.vm.error, 12., 400., t.danger).wrap()),
        );
    }
    let mut dock = col()
        .key("composer-dock")
        .w_full()
        .px(gutter + 11.)
        .pb(20.)
        .items_center()
        .gap(7.);
    for (id, a) in &s.vm.conversation.approval {
        dock = dock.child(approval_card(s, *id, a, t));
    }
    area.child(dock.child(composer(s, t, viewport.1)))
}
