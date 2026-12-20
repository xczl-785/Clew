//! Files pane: workspace-files.css and WorkspaceFiles.tsx, without a document preview.
use super::{workspace::*, *};

const ROW: f32 = 30.;
const INSET: f32 = 8.;
const NEST: f32 = 13.;

fn directory(s: &Window, t: Tokens, folder: &str, depth: usize) -> Vec<El> {
    let entries = if s.vm.folder == folder {
        Some(&s.vm.files)
    } else {
        s.file_tree_cache.get(folder)
    };
    entries
        .into_iter()
        .flatten()
        .enumerate()
        .flat_map(|(i, entry)| {
            let path = &entry.path;
            let name = basename(path);
            let key = if depth == 0 {
                format!("file:{i}")
            } else {
                format!("file:{path}")
            };
            let dir = entry.kind == EntryKind::Directory;
            let expanded = dir && s.file_tree_open.contains(path);
            let disclosure = if dir {
                workspace_glyph(if expanded { &DOWN } else { &RIGHT }, 13., t.native_quiet)
            } else {
                el().w(13.).shrink_by(0.)
            };
            let ico = if !dir {
                &FILE
            } else if expanded {
                &OPEN_FOLDER
            } else {
                &FOLDER
            };
            let row = row()
                .key(key)
                .role("treeitem")
                .label(name)
                .w_full()
                .min_h(ROW)
                .pl(INSET + NEST * depth as f32)
                .pr(INSET)
                .radius(5.)
                .center_y()
                .gap(7.)
                .child(disclosure)
                .child(workspace_glyph(ico, 16., t.native_quiet))
                .child(label(name, 13., 400., t.ink).min_w(0.).truncate_fade());
            let tile = if dir {
                let target = path.clone();
                row.focusable(true)
                    .focus_ring(2., -2., t.focus)
                    .hover(t.hover)
                    .on_press(move |s: &mut Window, _: &mut Tx| {
                        if !s.file_tree_open.remove(&target) {
                            s.file_tree_open.insert(target.clone());
                            s.dispatch(Action::Files(target.clone()));
                        }
                    })
            } else {
                row
            };
            let descendants = if expanded && depth < 48 {
                directory(s, t, path, depth + 1)
            } else {
                vec![]
            };
            std::iter::once(tile).chain(descendants)
        })
        .collect()
}

fn result_item(t: Tokens, entry: &clew_workspace::FileEntry, index: usize, selected: bool) -> El {
    let (parent, name) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
    let mut text = col().grow(1.).min_w(0.).child(
        label(name, 13., 400., t.ink)
            .font(font(13., 400.).lh(18.))
            .truncate_fade(),
    );
    if !parent.is_empty() {
        text = text.child(
            label(&entry.path, 12., 400., t.native_quiet)
                .font(font(12., 400.).lh(16.))
                .truncate_fade(),
        );
    }
    row()
        .key(format!("file-result:{index}"))
        .role("treeitem")
        .label(&entry.path)
        .w_full()
        .min_h(ROW)
        .px(INSET)
        .py(5.)
        .radius(5.)
        .fill(if selected {
            t.hover
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .gap(7.)
        .center_y()
        .child(workspace_glyph(&FILE, 16., t.native_quiet))
        .child(text)
}

pub(super) fn view(s: &Window, t: Tokens) -> El {
    let title = s.vm.repo.as_deref().map(basename).unwrap_or("");
    let placeholder = s.label("Find files", "筛选文件");
    let value = s.file_filter.text.to_string();
    let mut results = col().key("file-tree").role("tree").w_full();
    if value.trim().is_empty() {
        results = results.children(directory(s, t, "", 0));
    } else if s.vm.file_matches.0 == value {
        results = results.children(
            s.vm.file_matches
                .1
                .iter()
                .enumerate()
                .map(|(i, file)| {
                    result_item(
                        t,
                        file,
                        i,
                        i == s
                            .file_result_choice
                            .min(s.vm.file_matches.1.len().saturating_sub(1)),
                    )
                })
                .collect::<Vec<_>>(),
        );
        if s.vm.file_matches.1.is_empty() && s.vm.error.is_empty() {
            results = results.child(
                label(
                    s.label("No matching files", "没有匹配的文件"),
                    12.,
                    400.,
                    t.native_quiet,
                )
                .padding(7.)
                .wrap(),
            );
        }
    } else {
        results = results.child(
            label(
                s.label("Finding files…", "正在查找文件…"),
                12.,
                400.,
                t.native_quiet,
            )
            .padding(7.),
        );
    }
    let mut field = row()
        .key("file-search")
        .w_full()
        .h(32.)
        .px(INSET)
        .gap(7.)
        .center_y()
        .radius(6.)
        .border(1., t.rule)
        .focus_within_ring(1., -1., t.focus)
        .child(workspace_glyph(&SEARCH, 14., t.native_quiet))
        .child(
            text_input(&s.file_filter, font(13., 400.))
                .key("find-files")
                .label(placeholder)
                .placeholder(placeholder, t.native_quiet)
                .color(t.ink)
                .grow(1.)
                .min_w(0.)
                .h(30.)
                .px(0.)
                .on_edit(|s: &mut Window| {
                    s.file_result_choice = 0;
                    &mut s.file_filter
                })
                .on_key_preview(|s: &mut Window, event, tx| {
                    if event.key == rune::Key::Escape && !s.file_filter.text.is_empty() {
                        s.file_result_choice = 0;
                        s.file_filter.replace_text("");
                        return true;
                    }
                    let results = s.vm.file_matches.1.len();
                    if results == 0 || s.vm.file_matches.0 != s.file_filter.text.to_string() {
                        return false;
                    }
                    let step = match event.key {
                        rune::Key::Up => results - 1,
                        rune::Key::Down => 1,
                        _ => return false,
                    };
                    s.file_result_choice = (s.file_result_choice.min(results - 1) + step) % results;
                    tx.scroll_into_view(format!("file-result:{}", s.file_result_choice));
                    true
                }),
        );
    if !value.is_empty() {
        field = field.child(
            icon_button(
                "file-filter-clear",
                s.label("Clear search", "清除搜索"),
                "close",
                t,
                |s: &mut Window, tx: &mut Tx| {
                    s.file_result_choice = 0;
                    s.file_filter.replace_text("");
                    tx.focus("find-files", false);
                },
            )
            .w(22.)
            .h(22.),
        );
    }
    let header = row()
        .key("directory-heading")
        .w_full()
        .h(39.)
        .px(12.)
        .gap(8.)
        .center_y()
        .child(workspace_glyph(&OPEN_FOLDER, 16., t.ink))
        .child(
            label(title, 13., 550., t.ink)
                .grow(1.)
                .min_w(0.)
                .truncate_fade(),
        )
        .child(
            icon_button(
                "refresh-files",
                s.label("Refresh folders", "刷新目录"),
                "refresh",
                t,
                |s, _| {
                    s.dispatch(Action::Files(String::new()));
                },
            )
            .w(28.)
            .h(28.),
        );
    col()
        .w_full()
        .h_full()
        .child(header)
        .child(separator(t))
        .child(col().w_full().padding(INSET).child(field))
        .child(
            col()
                .key("workspace-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .px(INSET)
                .pb(10.)
                .scroll(ScrollSpec::default())
                .child(results),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_rebuild_keeps_filter_fixed_and_only_expanded_directory_rows() {
        let mut state = Window::default();
        crate::showcase(&mut state);
        state.file_tree_cache.insert(
            "src".into(),
            vec![clew_workspace::FileEntry {
                path: "src/main.rs".into(),
                kind: EntryKind::File,
            }],
        );
        let mut runtime = crate::spec()
            .with_state(state)
            .headless_runtime((1200., 800.), rune::Env::new(false, 2.));
        runtime.frame(0.);
        fn geometry(runtime: &rune::Runtime<Window>, key: &str) -> Option<[f32; 4]> {
            runtime
                .elements()
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
        }
        let filter = geometry(&runtime, "file-search").expect("filter");
        let root = geometry(&runtime, "file:0").expect("folder");
        assert_eq!(filter[3], 32.);
        assert_eq!(root[3], 30.);
        assert!(geometry(&runtime, "file:src/main.rs").is_none());
        runtime.update(|s, _| {
            s.file_tree_open.insert("src".into());
        });
        runtime.frame(0.05);
        let nested = geometry(&runtime, "file:src/main.rs").expect("expanded child");
        assert_eq!(nested[1], root[1] + root[3]);
        assert_eq!(geometry(&runtime, "file-search"), Some(filter));
    }
}
