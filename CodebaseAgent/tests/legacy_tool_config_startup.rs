//! Real executable startup, with synthetic homes and no provider or GUI window.
//! Unit tests cover ConfigStore failure injection; these guard its entry-point ownership.
use codebase_agent::app_server_client::{
    Client,
    wire::{Command, VERSION},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Stdio,
    time::{Duration, SystemTime},
};
use tokio::{io::AsyncWriteExt, process::Command as Process, time::timeout};

const OLD_DEFAULTS: &[u8] =
    b"{\n  \"tools\": { \"parallel_limit\": 2, \"execution_capacity\": 2 }\n}\n";

struct Fixture {
    _directory: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
    config: PathBuf,
}
impl Fixture {
    fn new(contents: Option<&[u8]>) -> Self {
        let directory = tempfile::Builder::new()
            .prefix("cba-tool-config-startup-")
            .tempdir()
            .unwrap();
        let root = directory.path().canonicalize().unwrap();
        let home = root.join("home");
        let repo = root.join("repo");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&repo).unwrap();
        let config = home.join(".cba/config.json");
        if let Some(bytes) = contents {
            fs::create_dir(config.parent().unwrap()).unwrap();
            fs::write(&config, bytes).unwrap();
        }
        Self {
            _directory: directory,
            home,
            repo,
            config,
        }
    }

    fn auxiliary(&self, suffix: &str) -> PathBuf {
        self.config.with_file_name(format!("config.json{suffix}"))
    }

    fn command(&self) -> Process {
        let mut command = Process::new(env!("CARGO_BIN_EXE_codebase-agent"));
        // No inherited API keys, vendor config roots, proxies, or real application home.
        command
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("LOCALAPPDATA", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join("config"))
            .env("XDG_DATA_HOME", self.home.join("data"))
            .env("CODEBASE_AGENT_LANG", "en")
            .current_dir(&self.repo)
            .kill_on_drop(true);
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        command
    }

    async fn sidecar(&self) {
        let mut command = self.command();
        command
            .args(["app-server", "--stdio", "--repo"])
            .arg(&self.repo)
            .arg("--config")
            .arg(&self.config)
            .stderr(Stdio::null());
        let client = Client::spawn(command, 2).unwrap();
        let hello = bounded(client.request(Command::Hello { version: VERSION }))
            .await
            .unwrap();
        assert_eq!(hello["version"], VERSION);
        assert_eq!(hello["repo"], self.repo.to_str().unwrap());
        assert!(hello["thread"].is_null());
        assert_eq!(
            bounded(client.request(Command::Ping)).await.unwrap()["busy"],
            false
        );
        bounded(client.request(Command::Close)).await.unwrap();
        bounded(client.close()).await.unwrap();
    }

    async fn read_only_entries(&self) {
        let output = bounded(
            self.command()
                .args(["config", "path", "--config"])
                .arg(&self.config)
                .output(),
        )
        .await
        .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            self.config.to_str().unwrap()
        );
        for operation in ["settings", "modelSettings"] {
            let result = self
                .desktop(json!({"op":operation, "repo":self.repo}), true)
                .await;
            assert_eq!(result["profiles"], json!([]), "{operation}: {result}");
        }
    }

    async fn desktop(&self, request: Value, success: bool) -> Value {
        let mut child = self
            .command()
            .arg("desktop-data")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        bounded(
            child
                .stdin
                .take()
                .unwrap()
                .write_all(request.to_string().as_bytes()),
        )
        .await
        .unwrap();
        let output = bounded(child.wait_with_output()).await.unwrap();
        assert_eq!(output.status.success(), success, "{request}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn assert_migrated(&self, original: &[u8]) {
        assert_eq!(fs::read(self.auxiliary(".bak")).unwrap(), original);
        let migrated: Value = serde_json::from_slice(&fs::read(&self.config).unwrap()).unwrap();
        assert_eq!(migrated["tools"], json!({"defaults_version":1}));
        for suffix in [".tmp", ".bak.tmp", ".rejected", ".rejected.tmp"] {
            assert!(!self.auxiliary(suffix).exists(), "leftover {suffix}");
        }
    }

    fn assert_no_migration_files(&self) {
        for suffix in [
            ".bak",
            ".tmp",
            ".bak.tmp",
            ".lock",
            ".rejected",
            ".rejected.tmp",
        ] {
            assert!(!self.auxiliary(suffix).exists(), "unexpected {suffix}");
        }
    }
}

async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    timeout(Duration::from_secs(10), future)
        .await
        .expect("startup fixture deadline")
}

#[derive(Debug, PartialEq)]
struct FileIdentity {
    bytes: Vec<u8>,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
}
impl FileIdentity {
    fn read(path: &std::path::Path) -> Self {
        let metadata = fs::metadata(path).unwrap();
        Self {
            bytes: fs::read(path).unwrap(),
            modified: metadata.modified().unwrap(),
            #[cfg(unix)]
            inode: {
                use std::os::unix::fs::MetadataExt;
                metadata.ino()
            },
        }
    }
}

#[tokio::test]
async fn desktop_sidecar_migrates_both_released_defaults_once_after_pure_reads() {
    for original in [
        OLD_DEFAULTS,
        br#"{ "tools": {"parallel_limit":2, "execution_capacity":null} }"#,
    ] {
        let fixture = Fixture::new(Some(original));
        let before = FileIdentity::read(&fixture.config);
        fixture.read_only_entries().await;
        assert_eq!(FileIdentity::read(&fixture.config), before);
        fixture.assert_no_migration_files();

        fixture.sidecar().await;
        fixture.assert_migrated(original);
        let migrated = FileIdentity::read(&fixture.config);
        let backup = FileIdentity::read(&fixture.auxiliary(".bak"));
        fixture.read_only_entries().await;
        fixture.sidecar().await;
        assert_eq!(FileIdentity::read(&fixture.config), migrated);
        assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);
    }
}

#[tokio::test]
async fn explicit_twos_after_versioned_migration_are_not_removed_again() {
    let fixture = Fixture::new(Some(OLD_DEFAULTS));
    fixture.sidecar().await;
    fixture.assert_migrated(OLD_DEFAULTS);
    let backup = FileIdentity::read(&fixture.auxiliary(".bak"));
    let explicit =
        b"{\"tools\":{\"defaults_version\":1,\"parallel_limit\":2,\"execution_capacity\":2}}\n";
    fs::write(&fixture.config, explicit).unwrap();
    let selected = FileIdentity::read(&fixture.config);
    fixture.read_only_entries().await;
    fixture.sidecar().await;
    assert_eq!(FileIdentity::read(&fixture.config), selected);
    assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);
}

#[tokio::test]
async fn startup_preserves_unmarked_single_and_mixed_limits_without_partial_migration() {
    for tools in [
        json!({"parallel_limit":2}),
        json!({"execution_capacity":2}),
        json!({"parallel_limit":null, "execution_capacity":2}),
        json!({"parallel_limit":1, "execution_capacity":2}),
        json!({"parallel_limit":2, "execution_capacity":3}),
        json!({"parallel_limit":3, "execution_capacity":3}),
    ] {
        let original = json!({"tools":tools}).to_string();
        let fixture = Fixture::new(Some(original.as_bytes()));
        let before = FileIdentity::read(&fixture.config);
        fixture.sidecar().await;
        assert_eq!(FileIdentity::read(&fixture.config), before, "{tools}");
        fixture.assert_no_migration_files();
    }
}

#[tokio::test]
async fn absent_and_empty_config_are_not_materialized_by_read_or_startup() {
    for contents in [None, Some(b"{}".as_slice())] {
        let fixture = Fixture::new(contents);
        let original = contents.map(|_| FileIdentity::read(&fixture.config));
        fixture.read_only_entries().await;
        fixture.sidecar().await;
        assert_eq!(fixture.config.exists(), contents.is_some());
        if let Some(original) = original {
            assert_eq!(FileIdentity::read(&fixture.config), original);
        }
        fixture.assert_no_migration_files();
    }
}

#[tokio::test]
async fn desktop_explicit_restore_keeps_old_limits_without_startup_remigrating() {
    let fixture = Fixture::new(Some(OLD_DEFAULTS));
    fixture.sidecar().await;
    fixture.assert_migrated(OLD_DEFAULTS);
    let backup = FileIdentity::read(&fixture.auxiliary(".bak"));
    let valid = fixture.desktop(json!({"op":"modelSettings"}), true).await;

    // The existing GUI offers restore for damaged current config, not as a hidden reset.
    let corruption = b"synthetic migration recovery failure";
    fs::write(&fixture.config, corruption).unwrap();
    let damaged_file = FileIdentity::read(&fixture.config);
    let damaged = fixture.desktop(json!({"op":"modelSettings"}), true).await;
    assert_eq!(damaged["status"], "invalid");
    assert_eq!(damaged["canRestore"], true);
    assert_eq!(FileIdentity::read(&fixture.config), damaged_file);
    let stale = fixture
        .desktop(
            json!({"op":"restoreModelConfig", "version":valid["version"]}),
            false,
        )
        .await;
    assert_eq!(stale["error"]["code"], "version_conflict");
    assert_eq!(FileIdentity::read(&fixture.config), damaged_file);

    let restored = fixture
        .desktop(
            json!({"op":"restoreModelConfig", "version":damaged["version"]}),
            true,
        )
        .await;
    assert_eq!(restored["status"], "empty"); // No model or credential was part of this fixture.
    let current: Value = serde_json::from_slice(&fs::read(&fixture.config).unwrap()).unwrap();
    assert_eq!(
        current["tools"],
        json!({"defaults_version":1, "parallel_limit":2, "execution_capacity":2})
    );
    assert_eq!(
        fs::read(fixture.auxiliary(".rejected")).unwrap(),
        corruption
    );
    assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);

    let restored_file = FileIdentity::read(&fixture.config);
    let rejected = FileIdentity::read(&fixture.auxiliary(".rejected"));
    fixture.sidecar().await;
    assert_eq!(FileIdentity::read(&fixture.config), restored_file);
    assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);
    assert_eq!(
        FileIdentity::read(&fixture.auxiliary(".rejected")),
        rejected
    );
}

// An actual terminal session without creating Terminal.app or any desktop window.
// Windows' stdio tests run above; this PTY interaction is deliberately Unix-only.
#[cfg(unix)]
mod terminal {
    use super::*;
    use std::{
        io::{Read, Write},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::process::CommandExt,
        },
        process::{Child, Command as NativeCommand},
        time::Instant,
    };

    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }

    fn run(fixture: &Fixture) {
        let mut master_fd = -1;
        let mut slave_fd = -1;
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // Own both descriptors returned by openpty, and only attach the child to the slave.
        let opened = unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        assert_eq!(opened, 0, "openpty: {}", std::io::Error::last_os_error());
        let mut master = unsafe { fs::File::from_raw_fd(master_fd) };
        let slave = unsafe { fs::File::from_raw_fd(slave_fd) };
        assert_ne!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) },
            -1
        );
        // The inherited process environment is cleared by the same fixture builder.
        let mut command: NativeCommand = fixture.command().into_std();
        command
            .args(["tui", "--repo"])
            .arg(&fixture.repo)
            .arg("--config")
            .arg(&fixture.config)
            .env("TERM", "xterm-256color")
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave.try_clone().unwrap());
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = OwnedChild(command.spawn().unwrap());
        drop(slave);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut output = Vec::new();
        let mut quit_sent = false;
        loop {
            let mut bytes = [0u8; 16384];
            match master.read(&mut bytes) {
                Ok(n) => output.extend_from_slice(&bytes[..n]),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(error) if error.raw_os_error() == Some(libc::EIO) => {}
                Err(error) => panic!("PTY read: {error}"),
            }
            let rendered = String::from_utf8_lossy(&output);
            // Wait for real application rendering before typing the ordinary quit key.
            if !quit_sent && rendered.contains("No model") && rendered.contains("Quit") {
                master.write_all(b"\x11").unwrap(); // Ctrl+Q, no model request.
                quit_sent = true;
            }
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(
                    quit_sent,
                    "TUI exited before an interactive frame: {status}: {rendered}"
                );
                assert!(
                    status.success(),
                    "TUI did not exit normally: {status}: {rendered}"
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "TUI startup/quit timed out: {rendered}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn real_tui_and_desktop_use_the_same_startup_migration_and_marker() {
        let fixture = Fixture::new(Some(OLD_DEFAULTS));
        run(&fixture);
        fixture.assert_migrated(OLD_DEFAULTS);
        let migrated = FileIdentity::read(&fixture.config);
        let backup = FileIdentity::read(&fixture.auxiliary(".bak"));
        fixture.sidecar().await;
        run(&fixture);
        assert_eq!(FileIdentity::read(&fixture.config), migrated);
        assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);

        fs::write(
            &fixture.config,
            b"{\"tools\":{\"defaults_version\":1,\"parallel_limit\":2,\"execution_capacity\":2}}",
        )
        .unwrap();
        let explicit = FileIdentity::read(&fixture.config);
        run(&fixture);
        assert_eq!(FileIdentity::read(&fixture.config), explicit);
        assert_eq!(FileIdentity::read(&fixture.auxiliary(".bak")), backup);
    }
}
