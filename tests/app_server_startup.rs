//! Startup failure compatibility of the real executable, isolated from user data.
use clew::app_server_client::{
    Client,
    wire::{Command, VERSION},
};
use clew::approvals::ApprovalMode;
use serde_json::json;
use std::{fs, path::PathBuf, process::Stdio, time::Duration};
use tokio::{process::Command as Process, time::timeout};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(clew::logging::new_operation_id());
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("home")).unwrap();
        fs::create_dir(root.join("repo")).unwrap();
        fs::write(root.join("config.json"), "{}").unwrap();
        Self(root)
    }

    fn command(&self) -> Process {
        let mut command = Process::new(env!("CARGO_BIN_EXE_clew"));
        command
            .current_dir(self.0.join("home"))
            .env("HOME", self.0.join("home"))
            .env("USERPROFILE", self.0.join("home"))
            .env("LOCALAPPDATA", self.0.join("home"))
            .env("XDG_DATA_HOME", self.0.join("home"))
            .env_remove("CLEW_DESKTOP_STARTUP_STATUS")
            .kill_on_drop(true);
        command
    }

    fn process_for(&self, id: &str) -> Process {
        let mut command = self.command();
        command
            .args(["app-server", "--stdio", "--resume", id, "--config"])
            .arg(self.0.join("config.json"));
        command
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Logging can independently report a lost diagnostic on either process shutdown.
// Compare the full functional diagnostic after removing only the logger's health line.
fn startup_diagnostic(stderr: &[u8]) -> String {
    std::str::from_utf8(stderr)
        .unwrap()
        .split_inclusive('\n')
        .filter(|line| {
            !line.starts_with("Diagnostic logging: dropped=")
                && !line.starts_with("诊断日志：丢弃 ")
        })
        .collect()
}

async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    timeout(Duration::from_secs(7), future)
        .await
        .expect("startup fixture deadline")
}

#[tokio::test]
async fn desktop_resume_lock_exit_status_is_opt_in_and_independent_of_locale() {
    use clew::{
        ConversationCatalog, RepositoryBinding, ThreadPermissionStore,
        local_data_root::LocalDataRoot,
    };
    let f = Fixture::new();
    let root = LocalDataRoot::new(f.0.join("home/.clew"));
    let repo = RepositoryBinding::new(f.0.join("repo")).unwrap();
    let catalog = ConversationCatalog::with_data_root(&root, repo).unwrap();
    let thread = "credential-named-fixture";
    let holder = catalog.create(thread).unwrap();
    ThreadPermissionStore::create(&holder, ApprovalMode::Ask).unwrap();

    // Verify the direct/no-model reopen and the prepared-model factory reopen.
    for with_model in [false, true] {
        if with_model {
            fs::write(f.0.join("config.json"), json!({"models":{
                "default_profile":"fixture",
                "services":{"fixture":{"base_url":"http://127.0.0.1:1/v1","auth":{"type":"none"}}},
                "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":40960}}
            }}).to_string()).unwrap();
        }
        let mut diagnostics = Vec::new();
        for locale in ["en", "zh-Hans", "zh-Hant"] {
            let start = |desktop: bool, id: &str| {
                let mut child = f.process_for(id);
                child.env("CLEW_LANG", locale).stderr(Stdio::piped());
                if desktop {
                    child.env("CLEW_DESKTOP_STARTUP_STATUS", "1");
                } else {
                    child.env_remove("CLEW_DESKTOP_STARTUP_STATUS");
                }
                child
            };
            let legacy = bounded(start(false, thread).output()).await.unwrap();
            let paired = bounded(start(true, thread).output()).await.unwrap();
            assert_eq!(legacy.status.code(), Some(1));
            assert_eq!(paired.status.code(), Some(45));
            assert!(legacy.stdout.is_empty() && paired.stdout.is_empty());
            let detail = startup_diagnostic(&paired.stderr);
            assert_eq!(startup_diagnostic(&legacy.stderr), detail);
            assert!(detail.contains("ThreadAlreadyActive"), "{detail}");
            diagnostics.push(detail);

            let missing = bounded(start(true, "missing-keyword-credential").output())
                .await
                .unwrap();
            assert_eq!(missing.status.code(), Some(1));
            assert!(missing.stdout.is_empty());

            // Opt-in must not alter the ordinary CLI's localized error or exit status.
            let cli = |desktop: bool| {
                let mut child = f.command();
                child
                    .args(["--resume", thread, "--config"])
                    .arg(f.0.join("config.json"))
                    .env("CLEW_LANG", locale);
                if desktop {
                    child.env("CLEW_DESKTOP_STARTUP_STATUS", "1");
                } else {
                    child.env_remove("CLEW_DESKTOP_STARTUP_STATUS");
                }
                child
            };
            let ordinary = bounded(cli(false).output()).await.unwrap();
            let inherited = bounded(cli(true).output()).await.unwrap();
            assert_eq!(ordinary.status.code(), Some(1));
            assert_eq!(inherited.status.code(), Some(1));
            assert_eq!(ordinary.stdout, inherited.stdout);
            assert_eq!(
                startup_diagnostic(&ordinary.stderr),
                startup_diagnostic(&inherited.stderr),
            );
        }
        assert_ne!(diagnostics[0], diagnostics[1]);
        assert_ne!(diagnostics[1], diagnostics[2]);
    }

    // A v1 client still acquires the same thread normally after the real writer releases.
    drop(holder);
    let client = Client::spawn(f.process_for(thread), 3).unwrap();
    let hello = bounded(client.request(Command::Hello { version: VERSION }))
        .await
        .unwrap();
    assert_eq!(hello["thread"], thread);
    bounded(client.close()).await.unwrap();
}
