//! Bounded local log files. All cooperating writers serialize budget decisions
//! through one directory lock; each live segment also has its own lifetime lock.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PREFIX: &str = "cba-log-";
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub(super) file_bytes: u64,
    pub(super) retention: Duration,
    pub(super) total_bytes: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            file_bytes: 20 * 1024 * 1024,
            retention: Duration::from_secs(14 * 86400),
            total_bytes: 500 * 1024 * 1024,
        }
    }
}

pub(super) struct Store {
    directory: PathBuf,
    run_id: String,
    policy: Policy,
    segment: Option<Segment>,
    sequence: u64,
    last_maintenance: SystemTime,
}

struct Segment {
    file: File,
    day: u64,
    bytes: u64,
}

struct Candidate {
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
}

impl Store {
    pub(super) fn new(directory: PathBuf, run_id: &str, policy: Policy) -> io::Result<Self> {
        if !valid_run_id(run_id) || policy.file_bytes == 0 || policy.total_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid log storage policy",
            ));
        }
        let metadata = fs::symlink_metadata(&directory)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid log directory",
            ));
        }
        let now = SystemTime::now();
        let mut store = Self {
            directory,
            run_id: run_id.to_owned(),
            policy,
            segment: None,
            sequence: 0,
            last_maintenance: now,
        };
        let _guard = directory_lock(&store.directory)?;
        store.clean(now, 0, true)?;
        store.rotate(now)?;
        Ok(store)
    }

    pub(super) fn write(&mut self, line: &[u8]) -> io::Result<()> {
        self.write_at(line, SystemTime::now())
    }

    fn write_at(&mut self, line: &[u8], now: SystemTime) -> io::Result<()> {
        let size = line.len() as u64;
        if size > self.policy.file_bytes || size > self.policy.total_bytes {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "log record exceeds storage budget",
            ));
        }
        let _guard = directory_lock(&self.directory)?;
        let rotate = self.segment.as_ref().is_none_or(|s| {
            s.day != utc_day(now) || s.bytes.saturating_add(size) > self.policy.file_bytes
        });
        if rotate {
            // Closing first makes the previous segment eligible for reclamation.
            self.flush()?;
            self.segment = None;
            self.clean(now, size, true)?;
            self.rotate(now)?;
            self.last_maintenance = now;
        } else {
            // Check the shared budget before every append, including other processes.
            // This is background-thread I/O, never a blocking producer operation.
            let expire = now
                .duration_since(self.last_maintenance)
                .unwrap_or_default()
                >= MAINTENANCE_INTERVAL;
            self.clean(now, size, expire)?;
            if expire {
                self.last_maintenance = now;
            }
        }
        let segment = self.segment.as_mut().expect("segment opened above");
        if let Err(error) = segment.file.write_all(line) {
            // A partial JSON line must not contaminate a subsequent successful write.
            // If rollback fails, abandon this segment and rotate on the next attempt.
            let restored = segment.file.set_len(segment.bytes).and_then(|()| {
                segment
                    .file
                    .seek(SeekFrom::Start(segment.bytes))
                    .map(|_| ())
            });
            if restored.is_err() {
                self.segment = None;
            }
            return Err(error);
        }
        segment.bytes += size;
        Ok(())
    }

    pub(super) fn maintain(&mut self) -> io::Result<()> {
        let now = SystemTime::now();
        if now
            .duration_since(self.last_maintenance)
            .unwrap_or_default()
            < MAINTENANCE_INTERVAL
        {
            return Ok(());
        }
        let _guard = directory_lock(&self.directory)?;
        self.clean(now, 0, true)?;
        self.last_maintenance = now;
        Ok(())
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        if let Some(segment) = &mut self.segment {
            segment.file.flush()?;
        }
        Ok(())
    }

    // Caller holds the directory lock for both creation and budget checks.
    fn rotate(&mut self, now: SystemTime) -> io::Result<()> {
        let day = utc_day(now);
        loop {
            let sequence = self.sequence;
            self.sequence = self.sequence.checked_add(1).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "log segment sequence exhausted",
                )
            })?;
            let name = format!("{PREFIX}{}-{day:010}-{sequence:020}.jsonl", self.run_id);
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(self.directory.join(name))
            {
                Ok(file) => {
                    file.try_lock().map_err(io::Error::from)?;
                    self.segment = Some(Segment {
                        file,
                        day,
                        bytes: 0,
                    });
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn clean(&self, now: SystemTime, incoming: u64, expire: bool) -> io::Result<()> {
        let mut candidates = Vec::new();
        let mut total = 0_u64;
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            if !entry.file_name().to_str().is_some_and(is_log_name) {
                continue;
            }
            let metadata = fs::symlink_metadata(entry.path())?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                continue;
            }
            total = total.saturating_add(metadata.len());
            candidates.push(Candidate {
                path: entry.path(),
                bytes: metadata.len(),
                modified: metadata.modified()?,
            });
        }
        candidates.sort_by(|a, b| a.modified.cmp(&b.modified).then(a.path.cmp(&b.path)));
        let mut first_error = None;
        for candidate in candidates {
            let expired = expire
                && now.duration_since(candidate.modified).unwrap_or_default()
                    >= self.policy.retention;
            if !expired && total.saturating_add(incoming) <= self.policy.total_bytes {
                continue;
            }
            match remove_closed(&candidate.path) {
                Ok(true) => total = total.saturating_sub(candidate.bytes),
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        if total.saturating_add(incoming) > self.policy.total_bytes {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "active log files exhaust storage budget",
            ));
        }
        Ok(())
    }
}

fn utc_day(now: SystemTime) -> u64 {
    now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86400
}

fn valid_run_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

pub(super) fn is_log_name(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix(PREFIX)
        .and_then(|s| s.strip_suffix(".jsonl"))
    else {
        return false;
    };
    let mut fields = stem.rsplitn(3, '-');
    let (Some(sequence), Some(day), Some(run)) = (fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    sequence.len() == 20
        && sequence.bytes().all(|c| c.is_ascii_digit())
        && day.len() == 10
        && day.bytes().all(|c| c.is_ascii_digit())
        && valid_run_id(run)
}

fn directory_lock(directory: &Path) -> io::Result<File> {
    let path = directory.join(".clew-log-cleanup.lock");
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid log maintenance lock",
            ));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

fn remove_closed(path: &Path) -> io::Result<bool> {
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    match file.try_lock() {
        Ok(()) => {
            // Windows cannot always delete a locked file. Creation and cleanup are
            // serialized by the directory lock, so no cooperating writer can reopen it.
            drop(file);
            fs::remove_file(path)?;
            Ok(true)
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "cba-log-storage-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn logs(&self) -> Vec<PathBuf> {
            fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.file_name().unwrap().to_str().is_some_and(is_log_name))
                .collect()
        }

        fn store(&self, run: &str, policy: Policy) -> Store {
            Store::new(self.0.clone(), run, policy).unwrap()
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn small_policy() -> Policy {
        Policy {
            file_bytes: 10,
            total_bytes: 30,
            retention: Duration::from_secs(86400),
        }
    }

    #[test]
    fn rotates_at_size_without_splitting_lines() {
        let dir = Directory::new();
        let mut store = dir.store("size", small_policy());
        store.write(b"1234\n").unwrap();
        store.write(b"5678\n").unwrap();
        store.write(b"abc\n").unwrap();
        drop(store);
        let mut contents: Vec<_> = dir.logs().iter().map(|p| fs::read(p).unwrap()).collect();
        contents.sort();
        assert_eq!(contents, vec![b"1234\n5678\n".to_vec(), b"abc\n".to_vec()]);
    }

    #[test]
    fn rotates_at_utc_day_change() {
        let dir = Directory::new();
        let mut store = dir.store("day", small_policy());
        let day = store.segment.as_ref().unwrap().day;
        store
            .write_at(b"one\n", UNIX_EPOCH + Duration::from_secs(day * 86400))
            .unwrap();
        store
            .write_at(
                b"two\n",
                UNIX_EPOCH + Duration::from_secs((day + 1) * 86400),
            )
            .unwrap();
        assert_eq!(dir.logs().len(), 2);
    }

    #[test]
    fn live_files_exhaust_budget_then_writing_recovers_after_close() {
        let dir = Directory::new();
        let policy = Policy {
            total_bytes: 10,
            ..small_policy()
        };
        let mut first = dir.store("first", policy);
        first.write(b"123456789\n").unwrap();
        let mut second = dir.store("second", policy);
        assert_eq!(
            second.write(b"ok\n").unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
        assert_eq!(dir.logs().len(), 2);
        drop(first);
        second.write(b"ok\n").unwrap();
        drop(second);
        assert_eq!(dir.logs().len(), 1);
        assert_eq!(fs::read(&dir.logs()[0]).unwrap(), b"ok\n");
    }

    #[test]
    fn cleanup_retains_active_unknown_and_directory_entries() {
        let dir = Directory::new();
        let mut first = dir.store("active", small_policy());
        first.write(b"live\n").unwrap();
        let active = dir.logs()[0].clone();
        let unknown = dir.0.join("other.jsonl");
        fs::write(&unknown, b"unrelated").unwrap();
        let disguised_directory = dir
            .0
            .join("cba-log-directory-0000000000-00000000000000000000.jsonl");
        fs::create_dir(&disguised_directory).unwrap();
        let second = dir.store(
            "other",
            Policy {
                retention: Duration::ZERO,
                ..small_policy()
            },
        );
        assert!(active.exists());
        assert_eq!(fs::read(unknown).unwrap(), b"unrelated");
        assert!(disguised_directory.is_dir());
        drop(first);
        let _guard = directory_lock(&dir.0).unwrap();
        second.clean(SystemTime::now(), 0, true).unwrap();
        assert!(!active.exists());
    }

    #[test]
    fn startup_removes_expired_closed_segments() {
        let dir = Directory::new();
        let mut first = dir.store("expired", small_policy());
        first.write(b"old\n").unwrap();
        drop(first);
        let old_path = dir.logs()[0].clone();
        File::options()
            .write(true)
            .open(&old_path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1)))
            .unwrap();
        let _second = dir.store("fresh", small_policy());
        assert!(!old_path.exists());
    }

    #[test]
    fn contention_is_nonblocking_and_recovers() {
        let dir = Directory::new();
        let mut store = dir.store("busy", small_policy());
        let guard = directory_lock(&dir.0).unwrap();
        assert_eq!(
            store.write(b"x\n").unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(guard);
        store.write(b"x\n").unwrap();
    }

    #[test]
    fn oversized_record_leaves_file_usable() {
        let dir = Directory::new();
        let mut store = dir.store("large", small_policy());
        assert_eq!(
            store.write(b"01234567890\n").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        store.write(b"ok\n").unwrap();
        drop(store);
        assert_eq!(fs::read(&dir.logs()[0]).unwrap(), b"ok\n");
    }

    #[test]
    fn failed_file_write_abandons_segment_and_next_write_recovers() {
        let dir = Directory::new();
        let mut store = dir.store("io-failure", small_policy());
        store.write(b"ok\n").unwrap();
        let original = dir.logs()[0].clone();
        let segment = store.segment.as_mut().unwrap();
        // Replace only the OS handle with a read-only handle to exercise a real
        // write_all failure and failed truncate, without platform-global changes.
        segment.file = File::open(&original).unwrap();
        segment.file.try_lock().unwrap();
        assert!(store.write(b"fail\n").is_err());
        assert!(store.segment.is_none());
        store.write(b"new\n").unwrap();
        drop(store);
        assert_eq!(fs::read(original).unwrap(), b"ok\n");
        assert_eq!(dir.logs().len(), 2);
    }

    #[test]
    fn duplicate_run_ids_create_distinct_segments() {
        let dir = Directory::new();
        let mut first = dir.store("same", small_policy());
        let mut second = dir.store("same", small_policy());
        first.write(b"one\n").unwrap();
        second.write(b"two\n").unwrap();
        assert_eq!(dir.logs().len(), 2);
    }

    #[test]
    fn maintenance_failure_can_be_retried_without_affecting_files() {
        let dir = Directory::new();
        let mut store = dir.store("retry", small_policy());
        store.write(b"ok\n").unwrap();
        store.last_maintenance = UNIX_EPOCH;
        let guard = directory_lock(&dir.0).unwrap();
        assert_eq!(
            store.maintain().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(store.last_maintenance, UNIX_EPOCH);
        drop(guard);
        store.maintain().unwrap();
        assert_ne!(store.last_maintenance, UNIX_EPOCH);
        store.flush().unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "Windows-only test restores the original writable file attribute"
    )]
    fn deletion_failure_is_reported_and_recovers() {
        let dir = Directory::new();
        let mut first = dir.store("readonly", small_policy());
        first.write(b"old\n").unwrap();
        drop(first);
        let old = dir.logs()[0].clone();
        let mut permissions = fs::metadata(&old).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&old, permissions.clone()).unwrap();
        let policy = Policy {
            retention: Duration::ZERO,
            ..small_policy()
        };
        assert!(Store::new(dir.0.clone(), "new", policy).is_err());
        assert!(old.exists());
        permissions.set_readonly(false);
        fs::set_permissions(&old, permissions).unwrap();
        let _store = dir.store("new", policy);
        assert!(!old.exists());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_ignores_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = Directory::new();
        let target = dir.0.join("unrelated");
        fs::write(&target, b"private").unwrap();
        let link = dir
            .0
            .join("cba-log-link-0000000000-00000000000000000000.jsonl");
        symlink(&target, &link).unwrap();
        let _store = dir.store(
            "new",
            Policy {
                retention: Duration::ZERO,
                ..small_policy()
            },
        );
        assert!(fs::symlink_metadata(link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(target).unwrap(), b"private");
    }
}
