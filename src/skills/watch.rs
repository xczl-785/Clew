//! Native filesystem notifications only invalidate discovery; they never install a catalog.
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const COALESCE: Duration = Duration::from_millis(200);

enum Message {
    Changed,
    Roots(Vec<PathBuf>, mpsc::Sender<Result<(), notify::Error>>),
    Stop,
}

struct Callback {
    active: AtomicBool,
    pending: AtomicBool,
    tx: mpsc::Sender<Message>,
    roots: RwLock<ObservationPaths>,
}

pub(crate) struct SkillWatcher {
    callback: Arc<Callback>,
    worker: Option<JoinHandle<()>>,
}

impl SkillWatcher {
    pub(crate) fn new(
        roots: Vec<PathBuf>,
        invalidate: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, notify::Error> {
        let (tx, rx) = mpsc::channel();
        let callback = Arc::new(Callback {
            active: AtomicBool::new(true),
            pending: AtomicBool::new(false),
            tx,
            roots: RwLock::new(observation_paths(&roots)),
        });
        let weak = Arc::downgrade(&callback);
        let mut watcher = notify::recommended_watcher(move |event| notify_event(&weak, event))?;
        let mut installed = BTreeMap::new();
        install_plan(&mut watcher, &mut installed, &roots)?;
        let weak = Arc::downgrade(&callback);
        let worker = thread::Builder::new()
            .name("skills-watch".into())
            .spawn(move || {
                run(watcher, installed, roots, rx, weak, invalidate);
            })
            .map_err(notify::Error::io)?;
        Ok(Self {
            callback,
            worker: Some(worker),
        })
    }

    /// Replace the known, authorized observation roots; this never discovers new sources.
    pub(crate) fn sync_roots(&mut self, roots: &[PathBuf]) -> Result<(), notify::Error> {
        let (tx, rx) = mpsc::channel();
        self.callback
            .tx
            .send(Message::Roots(roots.to_vec(), tx))
            .map_err(|_| notify::Error::generic("skills watcher stopped"))?;
        rx.recv()
            .map_err(|_| notify::Error::generic("skills watcher stopped"))?
    }
}

impl Drop for SkillWatcher {
    fn drop(&mut self) {
        self.callback.active.store(false, Ordering::Release);
        let _ = self.callback.tx.send(Message::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn notify_event(callback: &Weak<Callback>, event: notify::Result<Event>) {
    let Some(callback) = callback.upgrade() else {
        return;
    };
    if !callback.active.load(Ordering::Acquire) {
        return;
    }
    let changed = match event {
        Ok(event) => {
            event.need_rescan()
                || (matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) && (event.paths.is_empty()
                    || event.paths.iter().any(|path| {
                        callback
                            .roots
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .matches(path)
                    })))
        }
        Err(error) => {
            tracing::warn!(%error, "Skills watcher reported an error; discovery invalidated");
            true
        }
    };
    if changed
        && callback.active.load(Ordering::Acquire)
        && !callback.pending.swap(true, Ordering::AcqRel)
    {
        let _ = callback.tx.send(Message::Changed);
    }
}

fn run(
    mut watcher: RecommendedWatcher,
    mut installed: BTreeMap<PathBuf, bool>,
    mut roots: Vec<PathBuf>,
    rx: mpsc::Receiver<Message>,
    callback: Weak<Callback>,
    invalidate: Arc<dyn Fn() + Send + Sync>,
) {
    let mut deadline: Option<Instant> = None;
    loop {
        let message = match deadline {
            Some(until) => rx.recv_timeout(until.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Message::Changed) => {
                deadline.get_or_insert_with(|| Instant::now() + COALESCE);
            }
            Ok(Message::Roots(next, reply)) => {
                roots = next;
                if let Some(callback) = callback.upgrade() {
                    *callback
                        .roots
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        observation_paths(&roots);
                }
                let _ = reply.send(install_plan(&mut watcher, &mut installed, &roots));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                deadline = None;
                let Some(callback) = callback.upgrade() else {
                    break;
                };
                // Clear before reconfiguration so a concurrent native event schedules another batch.
                callback.pending.store(false, Ordering::Release);
                if !callback.active.load(Ordering::Acquire) {
                    break;
                }
                // A root may have been deleted and recreated during this batch. Its spelling
                // can exist again while the old OS watch still refers to the removed object.
                for path in installed.keys() {
                    let _ = watcher.unwatch(path);
                }
                installed.clear();
                *callback
                    .roots
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = observation_paths(&roots);
                if let Err(error) = install_plan(&mut watcher, &mut installed, &roots) {
                    tracing::warn!(%error, "Skills watch registration failed; full Turn scans remain available");
                }
                if callback.active.load(Ordering::Acquire) {
                    invalidate();
                }
            }
        }
    }
    // Release subscriptions before the native watcher is dropped. notify owns backend shutdown.
    for path in installed.keys() {
        let _ = watcher.unwatch(path);
    }
}

struct ObservationPaths {
    trees: Vec<PathBuf>,
    link_entries: Vec<PathBuf>,
}

impl ObservationPaths {
    fn matches(&self, path: &std::path::Path) -> bool {
        self.link_entries.iter().any(|entry| entry == path)
            || self
                .trees
                .iter()
                .any(|root| path.starts_with(root) || root.starts_with(path))
    }
}

fn observation_paths(roots: &[PathBuf]) -> ObservationPaths {
    let mut paths = ObservationPaths {
        trees: roots.to_vec(),
        link_entries: Vec::new(),
    };
    for root in roots {
        // Native notifications may spell a link with its physical parent's
        // path. Match only that entry: observing the link must not turn its
        // entire parent directory into a Skills discovery root.
        paths.link_entries.extend(symlink_entries(root));
        if let Some(existing) = root.ancestors().find(|path| path.is_dir())
            && let Ok(canonical) = std::fs::canonicalize(existing)
            && let Ok(suffix) = root.strip_prefix(existing)
        {
            paths.trees.push(canonical.join(suffix));
        }
    }
    paths
}

fn install_plan(
    watcher: &mut RecommendedWatcher,
    installed: &mut BTreeMap<PathBuf, bool>,
    roots: &[PathBuf],
) -> Result<(), notify::Error> {
    let plan = watch_plan(roots);
    // Deleted paths can leave an OS subscription unusable even at the same spelling.
    let obsolete = installed
        .iter()
        .filter(|(path, recursive)| plan.get(*path) != Some(recursive) || !path.exists())
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    for path in obsolete {
        let _ = watcher.unwatch(&path);
        installed.remove(&path);
    }
    let mut failure = None;
    for (path, recursive) in plan {
        if installed.contains_key(&path) {
            continue;
        }
        let mode = if recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        match watcher.watch(&path, mode) {
            Ok(()) => {
                installed.insert(path, recursive);
            }
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(()), Err)
}

fn symlink_entries(root: &std::path::Path) -> impl Iterator<Item = PathBuf> + '_ {
    root.ancestors().filter_map(|ancestor| {
        if !std::fs::symlink_metadata(ancestor)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
        let parent = ancestor.parent()?;
        let parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_owned());
        Some(parent.join(ancestor.file_name()?))
    })
}

fn watch_plan(roots: &[PathBuf]) -> BTreeMap<PathBuf, bool> {
    let mut plan = BTreeMap::new();
    for root in roots {
        let mut existing = root.as_path();
        while !existing.is_dir() {
            let Some(parent) = existing.parent() else {
                break;
            };
            existing = parent;
        }
        if !existing.is_dir() {
            continue;
        }
        let target = std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_owned());
        let recursive = root.is_dir();
        plan.entry(target.clone())
            .and_modify(|value| *value |= recursive)
            .or_insert(recursive);
        if let Some(parent) = target.parent() {
            plan.entry(parent.to_owned()).or_insert(false);
        }
        // A symlink's native entry can be replaced while its canonical target survives.
        if let Some(parent) = existing.parent() {
            let parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_owned());
            plan.entry(parent).or_insert(false);
        }
        // A source may pass through a symlink above the final root. Observe the link
        // entry too, rather than only the old canonical destination's parent.
        for entry in symlink_entries(root) {
            if let Some(parent) = entry.parent() {
                plan.entry(parent.to_owned()).or_insert(false);
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "cba-skill-watch-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn watcher(roots: Vec<PathBuf>) -> (SkillWatcher, Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let watcher = SkillWatcher::new(
            roots,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        )
        .unwrap();
        (watcher, rx)
    }

    fn changed(rx: &Receiver<()>) {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("native change invalidates discovery");
        // Consume any backend duplicate already delivered, without assuming one event per write.
        while rx.try_recv().is_ok() {}
    }

    #[test]
    fn native_add_edit_rename_delete_invalidate() {
        let dir = Directory::new();
        let (_watcher, rx) = watcher(vec![dir.0.clone()]);
        let file = dir.0.join("SKILL.md");
        fs::write(&file, "first").unwrap();
        changed(&rx);
        fs::write(&file, "second").unwrap();
        changed(&rx);
        let renamed = dir.0.join("renamed.md");
        fs::rename(&file, &renamed).unwrap();
        changed(&rx);
        fs::remove_file(&renamed).unwrap();
        changed(&rx);
    }

    #[test]
    fn missing_root_appears_is_deleted_and_recreated() {
        let dir = Directory::new();
        let root = dir.0.join("missing").join("skills");
        let (_watcher, rx) = watcher(vec![root.clone()]);
        fs::create_dir_all(&root).unwrap();
        changed(&rx);
        fs::write(root.join("SKILL.md"), "body").unwrap();
        changed(&rx);
        fs::remove_dir_all(root.parent().unwrap()).unwrap();
        changed(&rx);
        fs::create_dir_all(&root).unwrap();
        changed(&rx);
        fs::write(root.join("new.md"), "new").unwrap();
        changed(&rx);
    }

    #[test]
    fn sync_switches_roots_and_drop_closes_callback() {
        let dir = Directory::new();
        let first = dir.0.join("one");
        let second = dir.0.join("two");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let (mut watcher, rx) = watcher(vec![first]);
        watcher.sync_roots(&[second.clone()]).unwrap();
        fs::write(second.join("SKILL.md"), "body").unwrap();
        changed(&rx);
        drop(watcher);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn access_is_ignored_error_and_rescan_invalidate_and_late_callback_is_inert() {
        use notify::event::{AccessKind, Flag};
        let dir = Directory::new();
        let (watcher, rx) = watcher(vec![dir.0.clone()]);
        let callback = Arc::downgrade(&watcher.callback);
        notify_event(
            &callback,
            Ok(Event::new(EventKind::Access(AccessKind::Any))),
        );
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(300)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        notify_event(
            &callback,
            Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)),
        );
        changed(&rx);
        notify_event(
            &callback,
            Err(notify::Error::generic("synthetic backend overflow")),
        );
        changed(&rx);
        drop(watcher);
        notify_event(
            &callback,
            Ok(Event::new(EventKind::Create(
                notify::event::CreateKind::Any,
            ))),
        );
        assert!(callback.upgrade().is_none());
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn ancestor_watch_ignores_unrelated_sibling_writes() {
        let dir = Directory::new();
        let root = dir.0.join("missing").join("skills");
        // This tests callback filtering, not the native watcher's independent
        // overflow and rescan events (which must still invalidate discovery).
        use notify::event::CreateKind;
        let (tx, rx) = mpsc::channel();
        let callback = Arc::new(Callback {
            active: AtomicBool::new(true),
            pending: AtomicBool::new(false),
            tx,
            roots: RwLock::new(observation_paths(std::slice::from_ref(&root))),
        });
        let created = |path| Ok(Event::new(EventKind::Create(CreateKind::Any)).add_path(path));
        let weak = Arc::downgrade(&callback);
        notify_event(&weak, created(dir.0.join("unrelated.md")));
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        notify_event(&weak, created(root.join("SKILL.md")));
        assert!(matches!(rx.try_recv(), Ok(Message::Changed)));
    }

    #[test]
    fn burst_is_coalesced_and_drop_discards_pending_notification() {
        let dir = Directory::new();
        let (watcher, rx) = watcher(vec![dir.0.clone()]);
        let callback = Arc::downgrade(&watcher.callback);
        for _ in 0..100 {
            notify_event(
                &callback,
                Ok(
                    Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
                        .add_path(dir.0.join("SKILL.md")),
                ),
            );
        }
        changed(&rx);
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(300)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        notify_event(
            &callback,
            Ok(Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan)),
        );
        drop(watcher);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn root_recreated_within_one_batch_is_watched_again() {
        let dir = Directory::new();
        let root = dir.0.join("skills");
        fs::create_dir(&root).unwrap();
        let (_watcher, rx) = watcher(vec![root.clone()]);
        fs::remove_dir(&root).unwrap();
        fs::create_dir(&root).unwrap();
        changed(&rx);
        fs::create_dir(root.join("nested")).unwrap();
        changed(&rx);
        fs::write(root.join("nested").join("SKILL.md"), "after replacement").unwrap();
        changed(&rx);
    }

    #[cfg(unix)]
    #[test]
    fn physical_parent_link_notifications_match_without_including_siblings() {
        let dir = Directory::new();
        let parent = dir.0.join("parent");
        let alias = dir.0.join("alias");
        let target = dir.0.join("elsewhere");
        fs::create_dir(&parent).unwrap();
        fs::create_dir_all(target.join("skills")).unwrap();
        std::os::unix::fs::symlink(&parent, &alias).unwrap();
        std::os::unix::fs::symlink(&target, parent.join("current")).unwrap();

        let observed = observation_paths(&[alias.join("current/skills")]);
        let physical = fs::canonicalize(&parent).unwrap();
        assert!(observed.matches(&physical.join("current")));
        assert!(!observed.matches(&physical.join("unrelated")));
        assert!(observed.matches(&fs::canonicalize(&target).unwrap().join("skills/SKILL.md")));
    }

    #[cfg(unix)]
    #[test]
    fn ancestor_symlink_replacement_observes_new_destination() {
        let dir = Directory::new();
        let first = dir.0.join("first");
        let second = dir.0.join("second");
        fs::create_dir_all(first.join("skills")).unwrap();
        fs::create_dir_all(second.join("skills")).unwrap();
        let link = dir.0.join("current");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let (_watcher, rx) = watcher(vec![link.join("skills")]);
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();
        changed(&rx);
        fs::write(second.join("skills").join("SKILL.md"), "new target").unwrap();
        changed(&rx);
    }
}
