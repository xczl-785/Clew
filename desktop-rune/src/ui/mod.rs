use super::*;
mod approvals;
mod changes;
mod compose;
mod controls;
mod dialogs;
mod diff;
mod files;
mod find;
pub(crate) use find::{Find, update as update_find};
mod sidebar;
mod theme;
mod thread;
mod workspace;
use approvals::*;
use compose::*;
use controls::*;
use dialogs::*;
use sidebar::*;
use theme::*;
use thread::*;
use workspace::workspace;

pub(super) fn view(s: &Window, cx: &mut Cx<Window>) -> El {
    let dark = cx.system_dark();
    let t = Tokens::new(dark);
    let width = cx.window_width();
    let (left, right) = if width <= 1050. {
        (192., 300.0f32.min(width * 0.32))
    } else {
        (208., (width * 0.30).clamp(360., 420.))
    };
    let left = if s.nav_collapsed { 47. } else { left };
    let right = right.min((width - left - 352.).max(250.));
    let mut workbench = row()
        .key("workbench")
        .on_key_preview(|s: &mut Window, e, tx| {
            if e.key == rune::Key::Command('k') {
                s.toggle_search(tx);
                return true;
            }
            if !s.searching && e.key == rune::Key::Command('f') {
                if !s.find.open {
                    find::toggle(s, tx);
                } else {
                    tx.focus("thread-find-input", false);
                }
                return true;
            }
            if e.key == rune::Key::Escape
                && s.find.open
                && !s.searching
                && !s.child_list_open
                && !s.models_open
                && !s.permissions_open
            {
                find::close(s, tx);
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
        .child(el().w(1.).h_full().fill(t.rule));
    if s.workspace_hidden || !s.workspace_expanded {
        workbench = workbench.child(conversation(
            s,
            t,
            dark,
            (
                width - left - if s.workspace_hidden { 0. } else { right },
                cx.window_height(),
            ),
        ));
    }

    if !s.workspace_hidden {
        workbench = workbench
            .child(el().key("workspace-divider").w(1.).h_full().fill(t.rule))
            .child(workspace(
                s,
                t,
                if s.workspace_expanded {
                    width - left
                } else {
                    right - 1.
                },
                cx.window_height(),
            ));
    }
    let mut overlays = Vec::new();
    composer_popups(s, t, dark, &mut overlays);
    search_dialog(s, t, dark, &mut overlays);
    children_dialog(s, t, dark, &mut overlays);
    rune_kit_core::root(workbench, overlays)
}
