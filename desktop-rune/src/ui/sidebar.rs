//! Navigation chrome and catalogue based on nav-polish.css.
use super::*;

fn command(
    id: &str,
    name: &str,
    image: &str,
    shortcut: Option<&str>,
    enabled: bool,
    t: Tokens,
    click: impl Fn(&mut Window, &mut Tx) + 'static,
) -> El {
    let body = row()
        .key(id)
        .role("button")
        .label(name)
        .focusable(true)
        .h(32.)
        .w_full()
        .pr(8.)
        .radius(10.)
        .center_y()
        .hover(t.hover)
        .press(t.selected)
        .disabled(!enabled)
        .on_press(click)
        .child(
            row()
                .w(28.)
                .h(32.)
                .center_y()
                .justify_center()
                .child(glyph(image, 16., t.muted)),
        )
        .child(label(name, 14., 400., t.ink).min_w(0.).truncate_fade());
    if let Some(keys) = shortcut {
        body.child(spacer()).child(label(keys, 10., 400., t.muted))
    } else {
        body
    }
}

fn thread_entry(s: &Window, t: Tokens, entry: &Value) -> Option<El> {
    let id = entry["id"].as_str()?.to_owned();
    let title = value(entry, &["title", "initialInput", "id"]);
    let selected = s.vm.thread.as_ref() == Some(&id);
    let status = if selected && !s.vm.conversation.approval.is_empty() {
        Some((
            "approval",
            t.warning_fg,
            s.label("Awaiting approval", "等待批准"),
        ))
    } else if selected && s.vm.conversation.turn.is_some() {
        Some(("refresh", t.focus, s.label("Working", "工作中")))
    } else {
        None
    };
    let mut entry = row()
        .key(format!("thread:{id}"))
        .role("button")
        .label(title)
        .focusable(true)
        .w_full()
        .h(32.)
        .pl(36.)
        .pr(27.)
        .gap(4.)
        .center_y()
        .radius(10.)
        .fill(if selected {
            t.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .press(t.selected)
        .on_press(move |s: &mut Window, _: &mut Tx| s.open(id.clone()))
        .child(
            label(title, 14., 400., t.ink)
                .min_w(0.)
                .grow(1.)
                .truncate_fade(),
        );
    if let Some((image, ink, _meaning)) = status {
        entry = entry.child(glyph(image, 16., ink));
    }
    Some(entry)
}

fn project_entry(s: &Window, t: Tokens, index: usize, path: &str) -> El {
    let selected = s.vm.repo.as_deref() == Some(path);
    let target = path.to_owned();
    let name = basename(path);
    let mut group = col().w_full().gap(1.).child(
        row()
            .key(format!("project:{index}"))
            .role("button")
            .label(name)
            .focusable(true)
            .w_full()
            .h(32.)
            .pr(54.)
            .center_y()
            .radius(10.)
            .fill(if selected {
                t.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(t.hover)
            .press(t.selected)
            .on_press(move |s: &mut Window, _: &mut Tx| s.dispatch(Action::Project(target.clone())))
            .child(
                row()
                    .w(28.)
                    .center_y()
                    .justify_center()
                    .child(glyph("folder", 16., t.muted)),
            )
            .child(label(name, 14., 500., t.ink).min_w(0.).truncate_fade()),
    );
    if selected {
        for thread in &s.vm.threads {
            if let Some(entry) = thread_entry(s, t, thread) {
                group = group.child(entry);
            }
        }
    }
    group
}

pub(super) fn nav(s: &Window, t: Tokens, width: f32) -> El {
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
    let rail = col().key("projects").h_full().shrink_by(0.).fill(t.shell);
    if s.nav_collapsed {
        return rail
            .w(47.)
            .px(8.)
            .child(row().h(48.).center_y().child(toggle));
    }

    let chrome = row()
        .w_full()
        .h(48.)
        .pl(8.)
        .pr(8.)
        .gap(6.)
        .center_y()
        .child(toggle)
        .child(label("Clew", 16., 650., t.ink).font(font(16., 650.).tracking(0.4)));
    let commands = col()
        .w_full()
        .px(8.)
        .pt(4.)
        .pb(16.)
        .gap(4.)
        .child(command(
            "new-conversation",
            s.label("New conversation", "新建对话"),
            "compose",
            None,
            s.vm.repo.is_some(),
            t,
            |s, _| {
                s.edit = None;
                s.dispatch(Action::New);
            },
        ))
        .child(command(
            "search",
            s.label("Find conversations", "查找会话"),
            "search",
            Some(if cfg!(target_os = "macos") {
                "⌘ K"
            } else {
                "Ctrl K"
            }),
            true,
            t,
            |s, tx| s.toggle_search(tx),
        ));
    let refresh = icon_button(
        "projects-refresh",
        s.label("Refresh projects", "刷新项目"),
        "refresh",
        t,
        |s, _| s.dispatch(Action::RefreshProjects),
    )
    .w(24.)
    .h(24.);
    let add = icon_button(
        "open-project",
        s.label("Open folder", "打开文件夹"),
        "plus",
        t,
        open_project,
    )
    .w(24.)
    .h(24.);
    let heading = row()
        .w_full()
        .pl(15.)
        .pr(8.)
        .pb(4.)
        .gap(2.)
        .center_y()
        .child(label(s.label("Projects", "项目"), 12., 400., t.muted))
        .child(spacer())
        .child(refresh)
        .child(add);
    let mut groups = col().w_full().px(8.).pb(12.).gap(6.);
    for (index, path) in s.vm.projects.iter().enumerate() {
        groups = groups.child(project_entry(s, t, index, path));
    }
    rail.w(width)
        .child(chrome)
        .child(commands)
        .child(heading)
        .child(
            col()
                .key("project-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(groups),
        )
}

pub(super) fn open_project(_: &mut Window, tx: &mut Tx) {
    tx.open_folder(
        rune::FileDialogOptions::default(),
        |s: &mut Window, result, _| {
            if let Ok(Some(path)) = result {
                s.dispatch(Action::AddProject(path.to_string_lossy().into_owned()));
            }
        },
    );
}
