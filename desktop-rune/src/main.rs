#![forbid(unsafe_code)]

mod bridge;
mod workspace_ui;
use workspace_ui::workspace;

use bridge::{Action, Client, ViewModel};
use clew_workspace::EntryKind;
use rune::{
    AppSpec, Color, Cx, El, ScrollSpec, TextEdit, TextStyle, Tx, Waker, col, el, row, spacer, text,
    text_input,
};
use rune_kit_core::{Dialog, Kit, Markdown, markdown::MarkdownStyle};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Pane {
    #[default]
    Files,
    Review,
    Children,
}

#[derive(Default)]
struct Window {
    client: Option<Client>,
    vm: ViewModel,
    draft: TextEdit,
    drafts: BTreeMap<(String, Option<String>), String>,
    search: TextEdit,
    search_observed: Option<(String, f64)>,
    search_sent: Option<String>,
    file_filter: TextEdit,
    file_query: Option<(String, f64, bool)>,
    file_tree_cache: BTreeMap<String, Vec<clew_workspace::FileEntry>>,
    file_tree_open: std::collections::BTreeSet<String>,
    review_hide_files: bool,
    review_wrap: bool,
    workspace_files_open: Option<bool>,
    workspace_review_open: bool,
    workspace_hidden: bool,
    workspace_new_tab: Option<bool>,
    workspace_new_tab_active: bool,
    child_list_open: bool,
    expanded_feedback: std::collections::BTreeSet<String>,
    approval_details: std::collections::BTreeSet<u64>,
    searching: bool,
    nav_collapsed: bool,
    edit: Option<Value>,
    edit_draft: TextEdit,
    pane: Pane,
    models_open: bool,
    permissions_open: bool,
    fork_open: bool,
    fork_selection: Option<u64>,
    pending: Option<(String, usize, u64)>,
}
impl Window {
    fn new() -> Self {
        let mut app = Self::default();
        if !std::env::args_os().any(|s| s == "--scene") {
            app.client = Some(Client::new());
        }
        app
    }
    fn dispatch(&self, action: Action) {
        if let Some(client) = &self.client {
            client.submit(action);
        }
    }
    fn send(&mut self, _: &mut Tx) {
        let content = self.draft.text.to_string();
        if content.trim().is_empty() || self.pending.is_some() {
            return;
        }
        self.pending = Some((
            content.clone(),
            self.vm.conversation.rows.len(),
            self.vm.conversation.steers_accepted,
        ));
        self.dispatch(Action::Send(content));
    }
    fn submit_edit(&mut self, _: &mut Tx) {
        let Some(anchor) = self.edit.clone() else {
            return;
        };
        let content = self.edit_draft.text.to_string();
        if content.trim().is_empty() || self.pending.is_some() {
            return;
        }
        self.pending = Some((
            content.clone(),
            self.vm.conversation.rows.len(),
            self.vm.conversation.steers_accepted,
        ));
        self.dispatch(Action::Edit(anchor, content));
    }
    fn open(&mut self, id: String) {
        self.searching = false;
        self.dispatch(Action::Open(id));
    }
    fn toggle_search(&mut self, tx: &mut Tx) {
        self.searching = !self.searching;
        if self.searching {
            self.nav_collapsed = false;
            self.search.replace_text("");
            self.search_observed = None;
            self.search_sent = None;
            tx.focus("session-search-input", false);
        }
    }
    fn cn(&self) -> bool {
        self.vm.locale.starts_with("zh")
    }
    fn label(&self, en: &'static str, cn: &'static str) -> &'static str {
        if self.cn() { cn } else { en }
    }
}

fn setup(s: &mut Window, waker: Waker) {
    if let Some(c) = &s.client {
        c.bind_waker(waker);
    }
}
fn poll(s: &mut Window, clock: f64, tx: &mut Tx) -> bool {
    if s.searching {
        let value: String = s.search.text.to_string().chars().take(256).collect();
        if let Some((_, due)) = s
            .search_observed
            .as_ref()
            .filter(|(seen, _)| *seen == value)
        {
            if *due <= clock && s.search_sent.as_ref() != Some(&value) {
                s.search_sent = Some(value.clone());
                s.dispatch(Action::Search(value));
            }
        } else {
            s.search_observed = Some((value, clock + 0.18));
            tx.wake_at(clock + 0.18);
        }
    }
    if s.pane == Pane::Files && !s.workspace_hidden {
        let value = s.file_filter.text.to_string();
        match s.file_query.as_mut() {
            Some((seen, due, sent)) if *seen == value => {
                if !*sent && *due <= clock {
                    *sent = true;
                    s.dispatch(Action::FindFiles(value));
                }
            }
            _ => {
                s.file_query = Some((value, clock + 0.18, false));
                tx.wake_at(clock + 0.18);
            }
        }
    }
    let Some(vm) = s.client.as_ref().and_then(Client::latest) else {
        return false;
    };
    if s.vm.repo != vm.repo {
        s.file_filter.replace_text("");
        s.file_query = None;
    }
    let changed = s.vm.thread != vm.thread;
    if let Some((pending, from, steers_before)) = s.pending.as_ref() {
        if vm.conversation.steers_accepted > *steers_before
            || (s.edit.is_some() && vm.conversation.edit_sequence > s.vm.conversation.edit_sequence)
            || vm
                .conversation
                .rows
                .iter()
                .skip(*from)
                .any(|r| r["kind"] == "user" && r["text"].as_str() == Some(pending))
        {
            if s.edit.is_some() {
                s.edit_draft.replace_text("");
            } else {
                s.draft.replace_text("");
            }
            s.pending = None;
            s.edit = None;
        } else if !vm.error.is_empty()
            || (s.vm.conversation.turn.is_some() && vm.conversation.turn.is_none())
        {
            s.pending = None;
        }
    }
    if (changed || s.vm.repo != vm.repo)
        && !((s.pending.is_some() || s.draft.text.is_empty())
            && s.vm.thread.is_none()
            && vm.thread.is_some()
            && s.vm.repo == vm.repo)
    {
        if let Some(repo) = s.vm.repo.clone() {
            let id = (repo, s.vm.thread.clone());
            if s.draft.text.is_empty() {
                s.drafts.remove(&id);
            } else {
                s.drafts.insert(id, s.draft.text.to_string());
            }
        }
        let draft = vm
            .repo
            .as_ref()
            .and_then(|p| s.drafts.get(&(p.clone(), vm.thread.clone())))
            .cloned()
            .unwrap_or_default();
        s.draft.replace_text(&draft);
        s.edit = None;
        s.pending = None;
    }
    if s.vm.repo != vm.repo {
        s.file_tree_cache.clear();
        s.file_tree_open.clear();
    } else if s.vm.folder != vm.folder {
        s.file_tree_cache
            .insert(s.vm.folder.clone(), s.vm.files.clone());
    }
    if changed {
        s.expanded_feedback.clear();
    }
    s.approval_details
        .retain(|id| vm.conversation.approval.contains_key(id));
    s.vm = vm;
    if changed {
        tx.scroll_to_bottom_instant("transcript");
    }
    true
}
#[derive(Clone, Copy)]
struct Tokens {
    shell: Color,
    conversation: Color,
    workspace: Color,
    rule: Color,
    ink: Color,
    muted: Color,
    hover: Color,
    selected: Color,
    message: Color,
    action: Color,
    inverse: Color,
    warning: Color,
    danger: Color,
}
fn rgb(hex: &str) -> Color {
    rune::hex(hex).expect("Clew visual token")
}
impl Tokens {
    fn new(dark: bool) -> Self {
        let c = |light, dark_hex| rgb(if dark { dark_hex } else { light });
        Self {
            shell: c("#f7f9fc", "#23262d"),
            conversation: c("#ffffff", "#1b1d22"),
            workspace: c("#f8f9fb", "#1b1d22"),
            rule: c("#e4e7ec", "#383e48"),
            ink: c("#1d232e", "#e9edf2"),
            muted: c("#555f6f", "#b0bac8"),
            hover: c("#edf0f4", "#303540"),
            selected: c("#e4e9f0", "#394250"),
            message: c("#eef0f4", "#2a2e36"),
            action: c("#242831", "#e6eaf0"),
            inverse: c("#ffffff", "#202329"),
            warning: c("#fff4da", "#332918"),
            danger: c("#a52435", "#ffa3ae"),
        }
    }
    fn kit(self, dark: bool) -> Kit {
        let mut k = Kit::neutral(dark);
        k.c.text_base = self.ink;
        k.c.text_strong = self.ink;
        k.c.text_muted = self.muted;
        k.c.bg_base = self.conversation;
        k.c.bg_deep = self.workspace;
        k.c.border_base = self.rule;
        k.c.surface_base = self.message;
        k
    }
}
fn font(px: f32, weight: f32) -> TextStyle {
    TextStyle::new(px, weight)
}
fn label(s: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(s.into()).font(font(size, weight)).color(color)
}
// The same 24-unit glyph paths shipped in the Electron workbench.
fn glyph(name: &str, size: f32, ink: Color) -> El {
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
        "down" => static_icon!(DOWN, "m7 10 5 5 5-5"),
        _ => return el(),
    };
    rune::icon(icon, size)
        .color(ink)
        .shrink_by(0.)
        .a11y_hidden()
}
fn button_frame(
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
        .h(30.)
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(7.)
        .hover(t.hover)
        .press(t.selected)
        .on_press(click)
}
fn icon_button(
    key: impl Into<String>,
    name: &str,
    icon: &str,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    button_frame(key, name, t, click)
        .w(28.)
        .px(0.)
        .justify_center()
        .child(glyph(icon, 14., t.ink))
}
fn button(
    key: impl Into<String>,
    name: impl Into<String>,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    let name = name.into();
    button_frame(key, &name, t, click)
        .child(label(name, 13., 500., t.ink).truncate_fade().a11y_hidden())
}
fn item(
    key: impl Into<String>,
    name: impl Into<String>,
    selected: bool,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    button(key, name, t, click)
        .w_full()
        .min_w(0.)
        .clip_rounded(7.)
        .fill(if selected {
            t.selected
        } else {
            Color::TRANSPARENT
        })
}
fn value<'a>(v: &'a Value, fields: &[&str]) -> &'a str {
    fields
        .iter()
        .find_map(|key| v[*key].as_str().filter(|s| !s.is_empty()))
        .unwrap_or_default()
}
fn basename(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}
fn nav(s: &Window, t: Tokens, width: f32) -> El {
    let toggle = icon_button(
        "toggle-sidebar",
        s.label("Toggle sidebar", "切换侧边栏"),
        "side",
        t,
        |s, _| {
            s.nav_collapsed = !s.nav_collapsed;
            if s.nav_collapsed {
                s.searching = false;
            }
        },
    );
    if s.nav_collapsed {
        return col()
            .key("projects")
            .w(47.)
            .h_full()
            .px(8.)
            .pt(12.)
            .fill(t.shell)
            .child(toggle);
    }
    let mut list = col().key("nav-body").w_full().gap(2.).px(8.).py(2.);
    for (index, path) in s.vm.projects.iter().enumerate() {
        let selected = s.vm.repo.as_ref() == Some(path);
        let repo = path.clone();
        list = list.child(
            button_frame(
                format!("project:{index}"),
                basename(path),
                t,
                move |s, _| s.dispatch(Action::Project(repo.clone())),
            )
            .w_full()
            .h(30.)
            .fill(if selected {
                t.selected
            } else {
                Color::TRANSPARENT
            })
            .child(glyph("folder", 14., t.muted))
            .child(label(basename(path), 13., 600., t.ink).truncate_fade()),
        );
        if selected {
            for entry in &s.vm.threads {
                let id = value(entry, &["id"]).to_owned();
                if id.is_empty() {
                    continue;
                }
                let title = value(entry, &["title", "initialInput", "id"]);
                let selected = s.vm.thread.as_ref() == Some(&id);
                list = list.child(
                    item(format!("thread:{id}"), title, selected, t, move |s, _| {
                        s.open(id.clone())
                    })
                    .ml(12.),
                );
            }
        }
    }
    col()
        .key("projects")
        .w(width)
        .h_full()
        .shrink_by(0.)
        .fill(t.shell)
        .child(
            col()
                .w_full()
                .px(8.)
                .pt(5.)
                .gap(2.)
                .child(
                    row()
                        .h(42.)
                        .px(6.)
                        .gap(12.)
                        .center_y()
                        .child(glyph("side", 15., t.muted))
                        .child(label("Clew", 16., 600., t.ink)),
                )
                .child(
                    button_frame(
                        "new-conversation",
                        s.label("New conversation", "新建对话"),
                        t,
                        |s, _| {
                            s.edit = None;
                            s.dispatch(Action::New);
                        },
                    )
                    .w_full()
                    .disabled(s.vm.repo.is_none())
                    .child(glyph("compose", 14., t.muted))
                    .child(label(
                        s.label("New conversation", "新建对话"),
                        13.,
                        500.,
                        t.ink,
                    )),
                )
                .child(
                    button_frame(
                        "search",
                        s.label("Find conversations", "查找会话"),
                        t,
                        |s, tx| s.toggle_search(tx),
                    )
                    .w_full()
                    .child(glyph("search", 14., t.muted))
                    .child(label(
                        s.label("Find conversations", "查找会话"),
                        13.,
                        500.,
                        t.ink,
                    )),
                )
                .child(
                    row()
                        .w_full()
                        .h(29.)
                        .pl(7.)
                        .center_y()
                        .child(label(s.label("Projects", "项目"), 12., 600., t.muted))
                        .child(spacer())
                        .child(icon_button(
                            "projects-refresh",
                            s.label("Refresh projects", "刷新项目"),
                            "refresh",
                            t,
                            |s, _| s.dispatch(Action::RefreshProjects),
                        ))
                        .child(icon_button(
                            "open-project",
                            s.label("Open folder", "打开文件夹"),
                            "plus",
                            t,
                            |_, tx| {
                                tx.open_folder(
                                    rune::FileDialogOptions::default(),
                                    |s: &mut Window, result, _| {
                                        if let Ok(Some(path)) = result {
                                            s.dispatch(Action::AddProject(
                                                path.to_string_lossy().into_owned(),
                                            ));
                                        }
                                    },
                                );
                            },
                        )),
                ),
        )
        .child(
            col()
                .key("project-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(list),
        )
}
fn markdown(body: impl Into<String>, t: Tokens, dark: bool, streaming: bool) -> El {
    let card_background = if dark { rgb("#272c35") } else { rgb("#f0f3f7") };
    let mut kit = t.kit(dark);
    kit.c.bg_deep = card_background;
    Markdown::new(body.into())
        .style(
            MarkdownStyle::neutral(dark)
                .text(t.ink)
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
                .unwrap_or("代码")
                .chars()
                .take(48)
                .collect::<String>();
            let mut head = row()
                .w_full()
                .h(28.)
                .px(9.)
                .gap(8.)
                .center_y()
                .child(label(language, 11., 400., t.muted))
                .child(spacer());
            if !frame.open {
                head = head.child(
                    row()
                        .key(format!("copy-code-{}", frame.index))
                        .role("button")
                        .label("复制所示代码")
                        .focusable(true)
                        .h(22.)
                        .center_y()
                        .gap(4.)
                        .px(4.)
                        .hover(t.hover)
                        .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(code.clone()))
                        .child(glyph("copy", 12., t.muted))
                        .child(label("复制所示代码", 11., 400., t.muted)),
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
fn transcript_row(v: &Value, s: &Window, t: Tokens, dark: bool) -> El {
    let cn = s.cn();
    let body = value(v, &["text", "content", "toolName", "tool", "name"]);
    let kind = value(v, &["kind"]);
    let anchor = v.get("editInput").cloned();
    match kind {
        "user" => {
            let mut box_ = row().w_full().justify_end();
            if anchor.is_some() && s.edit.as_ref() == anchor.as_ref() {
                return box_.child(inline_edit(s, t));
            }
            let content = body.to_owned();
            let bubble = col()
                .key("user-message-bubble")
                .max_w(430.)
                .px(16.)
                .py(10.)
                .radius(18.)
                .fill(t.message)
                .child(
                    label(body, 14., 400., t.ink)
                        .key("user-message-body")
                        .font(font(14., 400.).lh(22.))
                        .wrap(),
                );
            if let Some(anchor) = anchor {
                box_ = box_.gap(5.).center_y().child(icon_button(
                    "edit-message",
                    s.label("Edit sent message", "编辑已发送消息"),
                    "pencil",
                    t,
                    move |s, tx| {
                        s.edit = Some(anchor.clone());
                        s.edit_draft.replace_text(&content);
                        tx.focus("edit-sent-input", false);
                    },
                ));
            }
            box_.child(bubble)
        }
        "assistant" => {
            let mut reply = col().w_full().gap(18.);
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
                        .gap(10.)
                        .child(label(elapsed, 11., 400., t.muted))
                        .child(el().h(1.).grow(1.).fill(t.rule)),
                );
            }
            reply.child(markdown(body, t, dark, false).key("assistant-content"))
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
                            markdown(content, t, dark, false)
                        } else {
                            label(content, 13., 400., t.ink).wrap()
                        }),
                );
            }
            card
        }
        "tool" | "tool_call" | "tool_output" | "status" => {
            let activity = value(v, &["activity"]);
            let state = match activity {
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
                _ => "",
            };
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(label("›", 13., 600., t.muted))
                .child(label(body, 13., 400., t.muted).wrap())
                .child(label(state, 12., 400., t.muted))
        }
        _ => label(body, 13., 400., t.muted).wrap(),
    }
}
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
fn composer(s: &Window, t: Tokens) -> El {
    let active = s.vm.conversation.turn.is_some();
    let placeholder = if active {
        s.label("Steer this turn…", "添加本轮指示…")
    } else if s.vm.repo.is_some() {
        s.label("Describe a task to Clew…", "向 Clew 描述任务…")
    } else {
        s.label("Open a local project first…", "先打开一个本地项目…")
    };
    let ready = s.vm.repo.is_some() && s.pending.is_none();
    let editor = text_input(&s.draft, font(14., 400.))
        .key("composer-input")
        .label(s.label("Message", "消息"))
        .placeholder(placeholder, t.muted)
        .color(t.ink)
        .w_full()
        .min_h(42.)
        .max_h(160.)
        .px(2.)
        .indent_with_tab(false)
        .disabled(!ready)
        .on_edit(|s: &mut Window| &mut s.draft)
        .on_submit(Window::send);
    let model = value(&s.vm.conversation.model, &["name", "model"]);
    let model = if model.is_empty() {
        s.label("Default", "默认")
    } else {
        model
    };
    let permission = value(
        &s.vm.conversation.mode,
        &["mode", "permission_mode", "permission"],
    );
    let permission = match permission {
        "auto" => s.label("Auto", "自动"),
        "full_access" => s.label("Full Access", "完全访问"),
        _ => s.label("Ask when needed", "需要时询问"),
    };
    let mut toolbar = row()
        .key("composer-toolbar")
        .w_full()
        .gap(6.)
        .center_y()
        .child(button("permission", permission, t, |s, _| {
            s.permissions_open = !s.permissions_open
        }))
        .child(spacer())
        .child(context(s, t))
        .child(button("model", model, t, |s, _| {
            s.models_open = !s.models_open
        }));
    if active {
        toolbar = toolbar.child(
            icon_button("stop", s.label("Stop", "停止"), "stop", t, |s, _| {
                s.dispatch(Action::Interrupt)
            })
            .radius(15.)
            .fill(t.hover),
        );
    }
    if !active || !s.draft.text.is_empty() {
        toolbar = toolbar.child(
            button_frame("send", s.label("Send", "发送"), t, Window::send)
                .w(30.)
                .px(0.)
                .justify_center()
                .radius(15.)
                .fill(if s.draft.text.is_empty() {
                    t.hover
                } else {
                    t.action
                })
                .child(glyph(
                    "send",
                    15.,
                    if s.draft.text.is_empty() {
                        t.muted
                    } else {
                        t.inverse
                    },
                ))
                .disabled(!ready || s.draft.text.is_empty()),
        );
    }
    let mut card = col()
        .key("composer")
        .w_full()
        .max_w(760.)
        .padding(10.)
        .gap(3.)
        .radius(15.)
        .fill(t.conversation)
        .border(1., t.rule)
        .child(editor)
        .child(toolbar);
    if s.models_open {
        if let Some(profiles) = s.vm.settings["profiles"].as_array() {
            for p in profiles {
                let id = value(p, &["id", "profile"]).to_owned();
                let name = value(p, &["displayName", "name", "model", "id"]);
                if id.is_empty() {
                    continue;
                }
                card = card.child(item(
                    format!("profile:{id}"),
                    name,
                    false,
                    t,
                    move |s, _| {
                        s.models_open = false;
                        s.dispatch(Action::SelectModel(id.clone()));
                    },
                ));
            }
        }
    }
    if s.permissions_open {
        for (mode, name) in [
            ("ask", s.label("Ask", "询问")),
            ("auto", s.label("Auto", "自动")),
            ("full_access", s.label("Full Access", "完全访问")),
        ] {
            card = card.child(item(
                format!("permission:{mode}"),
                name,
                false,
                t,
                move |s, _| {
                    s.permissions_open = false;
                    s.dispatch(Action::SetPermission(mode));
                },
            ));
        }
    }
    card
}
fn has_live_tail(s: &Window) -> bool {
    !s.vm.conversation.preview.is_empty()
}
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
fn approval_card(s: &Window, id: u64, a: &Value, t: Tokens, dark: bool) -> El {
    let tool = value(a, &["tool"]);
    let reason = value(a, &["reason"]);
    let parsed = a["arguments"]
        .as_str()
        .and_then(|v| serde_json::from_str(v).ok());
    let args = parsed.as_ref().unwrap_or(&a["arguments"]);
    let scope = &a["scope"]; // Runtime host scope, never model-supplied arguments.
    let amber = if dark { rgb("#ecc481") } else { rgb("#845411") };
    let details = s.approval_details.contains(&id);
    let mut body = col()
        .w_full()
        .gap(5.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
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
                    label(approval_target(s, a, args), 14., 600., t.ink)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                )
                .child(label(
                    s.label("Awaiting approval", "待审批"),
                    12.,
                    400.,
                    amber,
                )),
        )
        .child(
            row()
                .pl(32.)
                .gap(4.)
                .child(label(s.label("Tool: ", "工具："), 12., 400., t.muted))
                .child(label(tool, 12., 400., t.ink)),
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
    for right in rights {
        body = body.child(
            row()
                .px(6.)
                .py(2.)
                .radius(5.)
                .fill(t.warning)
                .child(label(right, 12., 500., t.ink).wrap()),
        );
    }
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
        .h(26.)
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
    let mut choices = row().w_full().pl(3.).gap(8.);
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
                    t.rule
                },
            ),
        );
    }
    row()
        .key(format!("approval:{id}"))
        .w_full()
        .max_w(760.)
        .radius(12.)
        .border(1., amber)
        .clip_rounded(12.)
        .fill(t.workspace)
        .child(el().w(3.).h_full().shrink_by(0.).fill(amber))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .px(10.)
                .pt(8.)
                .pb(5.)
                .gap(8.)
                .child(body)
                .child(choices),
        )
}
fn transcript_tail(s: &Window, t: Tokens, dark: bool) -> El {
    let mut tail = col().w_full().gap(8.);
    if !s.vm.conversation.preview.is_empty() {
        tail = tail.child(col().w_full().max_w(760.).pb(10.).child(markdown(
            s.vm.conversation.preview.clone(),
            t,
            dark,
            true,
        )));
    }
    tail
}
fn conversation(s: &Window, t: Tokens, dark: bool) -> El {
    let title =
        s.vm.threads
            .iter()
            .find(|v| v["id"].as_str() == s.vm.thread.as_deref())
            .map(|v| value(v, &["title", "initialInput", "id"]))
            .unwrap_or("");
    let mut header = row()
        .key("conversation-header")
        .w_full()
        .h(48.)
        .px(14.)
        .center_y()
        .gap(8.);
    if s.vm.thread.is_some() {
        header = header.child(glyph("folder", 14., t.muted));
    }
    header = header.child(
        label(title, 14., 600., t.ink)
            .font(font(14., 600.).lh(20.))
            .min_w(0.)
            .max_w(420.)
            .truncate_fade(),
    );
    if let Some(repo) = s.vm.repo.as_deref() {
        header = header.child(el().w(1.).h(14.).fill(t.rule)).child(label(
            basename(repo),
            12.,
            400.,
            t.muted,
        ));
    }
    header = header.child(spacer());
    if s.vm.thread.is_some() {
        header = header.child(icon_button(
            "fork",
            s.label("Fork conversation", "分叉会话"),
            "branch",
            t,
            |s, _| {
                s.fork_open = !s.fork_open;
                if s.fork_open {
                    s.fork_selection = None;
                    s.dispatch(Action::ForkPoints);
                }
            },
        ));
        header = header.child(
            button("subagent-records", "◇", t, |s, _| {
                s.child_list_open = !s.child_list_open;
                if s.child_list_open {
                    s.workspace_hidden = false;
                    s.workspace_new_tab_active = false;
                    s.pane = Pane::Children;
                    s.dispatch(Action::Children);
                } else {
                    s.pane = Pane::Files;
                    s.dispatch(Action::Files(String::new()));
                }
            })
            .label(s.label("Subagent records", "子代理记录")),
        );
    }
    header = header.child(icon_button(
        "toggle-workspace",
        if s.workspace_hidden {
            s.label("Show workspace", "显示工作区")
        } else {
            s.label("Hide workspace", "隐藏工作区")
        },
        "workspace",
        t,
        |s, _| s.workspace_hidden = !s.workspace_hidden,
    ));
    let mut area = col()
        .key("conversation")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(t.conversation)
        .child(header)
        .child(el().w_full().h(1.).fill(t.rule));
    let timeline = col()
        .key("transcript-rows")
        .growth(rune::GrowthSpec::default())
        .virtual_rows_version((s.vm.thread.as_deref(), s.vm.conversation.history_revision))
        .w_full()
        .max_w(760.)
        .gap(12.)
        .px(2.)
        .pt(30.)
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
                    |row| transcript_row(row, s, t, dark).pb(12.),
                )
            },
        );
    let transcript = col()
        .key("transcript")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(34.)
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
        .px(34.)
        .pb(20.)
        .items_center()
        .gap(7.);
    for (id, a) in &s.vm.conversation.approval {
        dock = dock.child(approval_card(s, *id, a, t, dark));
    }
    area.child(dock.child(composer(s, t)))
}
fn search_dialog(s: &Window, t: Tokens, dark: bool, layers: &mut Vec<El>) {
    if !s.searching {
        return;
    }
    let prompt = s.label("Title or original question", "标题或最初提问");
    let mut results = col().w_full().gap(4.).min_h(0.).max_h(370.);
    if s.search_sent.as_deref() == Some(&s.search.text.to_string()) {
        for entry in &s.vm.search_results {
            let id = value(entry, &["id"]).to_owned();
            let project = value(entry, &["project"]).to_owned();
            let repo = project.clone();
            let title = value(entry, &["title", "firstPrompt", "id"]);
            let mut row = col()
                .w_full()
                .px(12.)
                .py(7.)
                .gap(4.)
                .radius(8.)
                .hover(t.hover)
                .key(format!("search:{project}:{id}"))
                .role("button")
                .label(title)
                .focusable(true)
                .on_press(move |s: &mut Window, _: &mut Tx| {
                    s.searching = false;
                    s.dispatch(Action::OpenSearch(repo.clone(), id.clone()));
                })
                .child(label(title, 14., 600., t.ink).truncate_fade())
                .child(label(basename(&project), 12., 400., t.muted));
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
        .pb(23.5)
        .gap(10.)
        .child(
            row()
                .w_full()
                .h(40.)
                .center_y()
                .px(10.)
                .gap(8.)
                .radius(7.)
                .border(1., t.rule)
                .child(glyph("search", 16., t.muted))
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
    kit.c.layer_01 = t.conversation;
    Dialog::new("session-search", s.label("Find conversations","查找会话"))
        .open(true).width(510.).fit().click_outside(true)
        .description(s.label("Search registered local projects by saved title or original question, including archives. Later messages are not searched.",
            "在已登记的本机项目中按真实标题或最初提问查找，包含归档。不搜索后续正文。"))
        .on_close(|s: &mut Window| s.searching = false).child(body)
        .build(&kit, layers);
}
fn inline_edit(s: &Window, t: Tokens) -> El {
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
            .disabled(pending || s.edit_draft.text.is_empty()),
        );
    col()
        .key("edit-inline")
        .w_full()
        .max_w(428.36)
        .mr(3.)
        .mt(14.)
        .padding(11.)
        .gap(3.)
        .radius(14.)
        .fill(t.message)
        .child(
            text_input(&s.edit_draft, font(14., 400.))
                .key("edit-sent-input")
                .label(name)
                .fill(t.conversation)
                .radius(8.)
                .border(1., t.rule)
                .color(t.ink)
                .px(8.)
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
fn fork_dialog(s: &Window, t: Tokens, dark: bool, layers: &mut Vec<El>) {
    if !s.fork_open {
        return;
    }
    let mut points = col().w_full().max_h(250.).gap(4.);
    for v in &s.vm.fork_candidates {
        let cutoff = v["cutoff"].as_u64().or(v["sequence"].as_u64());
        if let Some(cutoff) = cutoff {
            let name = format!(
                "#{} · {}",
                v["ordinal"].as_u64().unwrap_or(cutoff),
                value(v, &["label", "title", "text"])
            );
            points = points.child(item(
                format!("fork-point:{cutoff}"),
                name,
                s.fork_selection == Some(cutoff),
                t,
                move |s, _| s.fork_selection = Some(cutoff),
            ));
        }
    }
    let body = col()
        .w_full()
        .gap(12.)
        .child(
            label(
                s.label(
                    "Include the selected completed turn, excluding everything after it",
                    "包含所选已结束轮，不带后续内容",
                ),
                13.,
                400.,
                t.muted,
            )
            .wrap(),
        )
        .child(points.scroll(ScrollSpec::default()))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.)
                .child(button(
                    "close-fork",
                    s.label("Close", "关闭"),
                    t,
                    |s, _| s.fork_open = false,
                ))
                .child(
                    button(
                        "create-fork",
                        s.label("Create fork", "创建分叉"),
                        t,
                        |s, _| {
                            if let Some(cutoff) = s.fork_selection.take() {
                                s.fork_open = false;
                                s.dispatch(Action::MakeFork(Some(cutoff)));
                            }
                        },
                    )
                    .fill(t.selected)
                    .disabled(s.fork_selection.is_none()),
                ),
        );
    Dialog::new("fork-dialog", s.label("Fork conversation", "分叉会话"))
        .open(true)
        .width(610.)
        .fit()
        .on_close(|s: &mut Window| s.fork_open = false)
        .child(body)
        .build(&t.kit(dark), layers);
}
fn view(s: &Window, cx: &mut Cx<Window>) -> El {
    let dark = cx.system_dark();
    let t = Tokens::new(dark);
    let width = cx.window_width();
    let (left, right) = if width <= 1050. {
        (192., 300.0f32.min(width * 0.32))
    } else {
        (208., (width * 0.30).clamp(360., 420.))
    };
    let mut workbench = row()
        .key("workbench")
        .on_key_preview(|s: &mut Window, e, tx| {
            if e.key == rune::Key::Command('k') {
                s.toggle_search(tx);
                return true;
            }
            if e.key == rune::Key::Escape && s.searching {
                s.searching = false;
                return true;
            }
            false
        })
        .w_full()
        .h_full()
        .fill(t.shell)
        .child(nav(s, t, left - 1.))
        .child(el().w(1.).h_full().fill(t.rule))
        .child(conversation(s, t, dark));
    if !s.workspace_hidden {
        workbench = workbench
            .child(el().key("workspace-divider").w(1.).h_full().fill(t.rule))
            .child(workspace(s, t, right));
    }
    let mut overlays = Vec::new();
    search_dialog(s, t, dark, &mut overlays);
    fork_dialog(s, t, dark, &mut overlays);
    rune_kit_core::root(workbench, overlays)
}
fn showcase(s: &mut Window) {
    s.vm.projects = vec!["/fixture/clew-fixture".into()];
    s.vm.repo = s.vm.projects.first().cloned();
    s.vm.thread = Some("fixture-thread".into());
    s.vm.threads = vec![
        json!({"id":"fixture-thread","title":"Workspace file review"}),
        json!({"id":"fixture-other","title":"Plan the next change"}),
    ];
    s.vm.conversation.rows = vec![
        json!({"kind":"user","text":"Review this workspace.\n请检查这个项目。"}),
        json!({"kind":"tool_call","text":"Inspect files","activity":"tool_finished"}),
        json!({"kind":"assistant","text":"The project is ready to review.\n\n```rust\nfn main() { println!(\"Hello\"); }\n```"}),
    ].into();
    s.vm.files = vec![
        clew_workspace::FileEntry {
            path: "src".into(),
            kind: EntryKind::Directory,
        },
        clew_workspace::FileEntry {
            path: "README.md".into(),
            kind: EntryKind::File,
        },
    ];
}
fn long(s: &mut Window) {
    showcase(s);
    s.vm.conversation.rows=(0..525).map(|i|json!({"kind":if i%2==0{"user"}else{"assistant"},"text":format!("Message {i} · 测试滚动")})).collect::<Vec<_>>().into();
}
fn review(s: &mut Window) {
    showcase(s);
    s.pane = Pane::Review;
    s.vm.changes = vec![clew_workspace::ChangedFile {
        path: "src/main.rs".into(),
        status: "Modified".into(),
        staged: false,
        unstaged: true,
    }];
    s.vm.patch = Some(clew_workspace::Patch {
        path: "src/main.rs".into(),
        patch: "diff --git a/src/main.rs b/src/main.rs\n@@ -1 +1 @@\n-fn old() {}\n+fn main() {}\n"
            .into(),
        truncated: false,
        binary: false,
    });
}
fn spec() -> AppSpec<Window> {
    AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[
            ("conversation", showcase),
            ("long", long),
            ("review", review),
        ],
        families: ("system-ui, PingFang SC, Microsoft YaHei", "ui-monospace"),
        ..AppSpec::new("Clew Desktop", (1200., 800.), Window::new, view)
    }
}
fn main() {
    rune::run(spec());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headless_runtime_mounts_three_panes_and_virtualizes_long_history() {
        let mut state = Window::default();
        long(&mut state);
        assert!(state.vm.conversation.rows.len() > 500);
        let mut rt = spec()
            .with_state(state)
            .headless_runtime((1200., 800.), rune::Env::new(false, 1.));
        rt.frame(0.);
        for key in [
            "projects",
            "conversation",
            "workspace",
            "transcript",
            "composer-input",
        ] {
            assert!(rt.find(key).is_some(), "{key}");
        }
        assert!(
            rt.find("fixture-thread:260").is_none(),
            "the complete history must not be mounted"
        );
        rt.update(|_, tx| tx.scroll_to_bottom_instant("transcript"));
        for i in 1..7 {
            rt.frame(i as f64 / 60.);
        }
        assert!(
            rt.find("fixture-thread:524").is_some(),
            "last row must be reachable"
        );
        assert!(
            rt.find("fixture-thread:0").is_none(),
            "scrolled-out root row must unmount"
        );
    }
}
