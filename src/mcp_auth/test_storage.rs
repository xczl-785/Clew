//! Explicit, per-fixture in-memory protected records for plugin lifecycle tests.
//! The system constructor uses these only for a root registered by a test.
use super::{OAuthError, ProtectedRecords};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, Vec<u8>>>);

impl ProtectedRecords for Memory {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, OAuthError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| OAuthError::Storage)?
            .get(name)
            .cloned())
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), OAuthError> {
        self.0
            .lock()
            .map_err(|_| OAuthError::Storage)?
            .insert(name.into(), value.into());
        Ok(())
    }
    fn clear(&self, name: &str) -> Result<(), OAuthError> {
        self.0.lock().map_err(|_| OAuthError::Storage)?.remove(name);
        Ok(())
    }
}

fn roots() -> &'static Mutex<BTreeMap<PathBuf, Arc<Memory>>> {
    static ROOTS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Memory>>>> = OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

fn key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    return dunce::simplified(path).to_owned();
    #[cfg(not(windows))]
    return path.to_owned();
}

pub(crate) struct Registration(PathBuf);

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut roots) = roots().lock() {
            roots.remove(&self.0);
        }
    }
}

pub(crate) fn register(path: &Path) -> Registration {
    let path = key(path);
    let mut roots = roots().lock().expect("test storage registry");
    assert!(
        !roots.contains_key(&path),
        "fixture root already registered"
    );
    roots.insert(path.clone(), Arc::new(Memory::default()));
    Registration(path)
}

pub(super) fn for_root(path: &Path) -> Option<Arc<dyn ProtectedRecords>> {
    roots()
        .lock()
        .ok()?
        .get(&key(path))
        .cloned()
        .map(|storage| storage as Arc<dyn ProtectedRecords>)
}

#[test]
fn registered_storage_is_shared_only_within_its_fixture_and_removed_on_drop() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let a_path = a.path().canonicalize().unwrap();
    let b_path = b.path().canonicalize().unwrap();
    let a = register(&a_path);
    let _b = register(&b_path);
    for_root(&a_path)
        .unwrap()
        .put("synthetic", b"test")
        .unwrap();
    assert_eq!(
        for_root(&a_path).unwrap().get("synthetic").unwrap(),
        Some(b"test".to_vec())
    );
    assert_eq!(for_root(&b_path).unwrap().get("synthetic").unwrap(), None);
    drop(a);
    assert!(for_root(&a_path).is_none());
}
