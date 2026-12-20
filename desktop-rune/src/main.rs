#![forbid(unsafe_code)]

mod bridge;
mod ui;
use ui::view;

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
    file_result_choice: usize,
    file_query: Option<(String, f64, bool)>,
    file_tree_cache: BTreeMap<String, Vec<clew_workspace::FileEntry>>,
    file_tree_open: std::collections::BTreeSet<String>,
    review_hide_files: bool,
    review_wrap: bool,
    workspace_files_open: Option<bool>,
    workspace_review_open: bool,
    workspace_hidden: bool,
    workspace_expanded: bool,
    workspace_new_tab: Option<bool>,
    workspace_new_tab_active: bool,
    child_list_open: bool,
    expanded_feedback: std::collections::BTreeSet<String>,
    approval_details: std::collections::BTreeSet<u64>,
    searching: bool,
    find: ui::Find,
    nav_collapsed: bool,
    edit: Option<Value>,
    edit_draft: TextEdit,
    pane: Pane,
    models_open: bool,
    model_filter: TextEdit,
    permissions_open: bool,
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
        return ui::update_find(s, tx);
    };
    if s.vm.repo != vm.repo {
        s.file_result_choice = 0;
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
        s.find = ui::Find::default();
    }
    s.approval_details
        .retain(|id| vm.conversation.approval.contains_key(id));
    s.vm = vm;
    ui::update_find(s, tx);
    if changed {
        tx.scroll_to_bottom_instant("transcript");
    }
    true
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
