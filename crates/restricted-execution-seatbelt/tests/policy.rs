#![cfg(target_os = "macos")]

use restricted_execution_seatbelt::{policy::prepare, request::*};
fn request() -> ExecutionRequest {
    ExecutionRequest {
        argv: vec!["/bin/sh".into(), "-c".into(), "printf ok".into()],
        cwd: "/".into(),
        environment: Environment::Explicit(vec!["PATH=/usr/bin:/bin".into()]),
        filesystem: FileSystemPolicy {
            broad_read: true,
            readwrite: vec!["/private/tmp/cba-policy-test".into()],
            readonly: vec!["/private/tmp/cba-policy-test/readonly".into()],
            denied: vec!["/private/tmp/cba-policy-test/secret".into()],
            ..Default::default()
        },
        network: NetworkMode::Deny,
    }
}
#[test]
fn restricted_command_preserves_arguments_and_uses_fixed_launcher() {
    let mut request = request();
    request.argv.extend([
        "with space".into(),
        "quote\"".into(),
        "".into(),
        "中文".into(),
    ]);
    let prepared = prepare(&request).unwrap();
    assert_eq!(prepared.argv[0], "/usr/bin/sandbox-exec");
    assert_eq!(
        &prepared.argv[prepared.argv.len() - request.argv.len()..],
        request.argv
    );
    assert!(prepared.argv.iter().any(|arg| arg == "--"));
}
#[test]
fn write_policy_carves_readonly_and_denied_paths_and_protects_ancestors() {
    let prepared = prepare(&request()).unwrap();
    let policy = &prepared.argv[2];
    assert!(policy.contains("require-not (literal (param \"WRITABLE_ROOT_0_EXCLUDED_0\"))"));
    assert!(policy.contains("deny file-write-unlink"));
    assert!(policy.contains("deny system-fcntl"));
    assert!(
        policy.contains(
            "deny file-read* file-read-data file-read-metadata file-write* file-write-data"
        )
    );
}
#[test]
fn unsupported_modes_are_rejected_before_execution() {
    let mut request = request();
    request.network = NetworkMode::HostLoopback;
    assert!(matches!(
        prepare(&request),
        Err(RequestError::UnsupportedPolicy)
    ));
    request.network = NetworkMode::Deny;
    request.environment = Environment::ProfileDefault;
    assert!(matches!(
        prepare(&request),
        Err(RequestError::UnsupportedPolicy)
    ));
}
#[test]
fn no_implicit_temp_writes_when_disabled() {
    let mut request = request();
    request.filesystem.readwrite.clear();
    let prepared = prepare(&request).unwrap();
    assert!(
        !prepared
            .argv
            .iter()
            .any(|value| value == "-DWRITABLE_ROOT_0=/private/tmp")
    );
}

mod native {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Command, Output};
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "seatbelt-policy-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(path.join("repo")).unwrap();
            Self(path.canonicalize().unwrap())
        }
        fn path(&self, relative: &str) -> String {
            self.0.join(relative).to_str().unwrap().to_string()
        }
        fn request(&self, script: &str) -> ExecutionRequest {
            ExecutionRequest {
                argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
                cwd: self.path("repo"),
                environment: Environment::Explicit(vec![
                    "PATH=/usr/bin:/bin:/usr/sbin:/sbin".into(),
                ]),
                filesystem: FileSystemPolicy {
                    broad_read: true,
                    readwrite: vec![self.path("repo")],
                    ..Default::default()
                },
                network: NetworkMode::Deny,
            }
        }
        fn run(&self, request: &ExecutionRequest) -> Output {
            let prepared = prepare(request).unwrap();
            let mut command = Command::new(&prepared.argv[0]);
            command
                .args(&prepared.argv[1..])
                .current_dir(&prepared.cwd)
                .env_clear();
            for entry in &prepared.environment {
                let (key, value) = entry.split_once('=').unwrap();
                command.env(key, value);
            }
            command.output().unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn real_readonly_deny_and_outside_write_restrictions() {
        let f = Fixture::new();
        std::fs::write(f.path("repo/readonly"), "original").unwrap();
        std::fs::write(f.path("repo/secret"), "secret").unwrap();
        let mut request=f.request("cat readonly; printf legal > legal; printf changed > readonly; cat secret; printf outside > ../outside");
        request.filesystem.readonly.push(f.path("repo/readonly"));
        request.filesystem.denied.push(f.path("repo/secret"));
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(
            std::fs::read_to_string(f.path("repo/readonly")).unwrap(),
            "original"
        );
        assert_eq!(
            std::fs::read_to_string(f.path("repo/legal")).unwrap(),
            "legal"
        );
        assert!(!PathBuf::from(f.path("outside")).exists());
        assert_eq!(output.stdout, b"original");
    }

    #[test]
    fn real_missing_readonly_is_protected_and_child_inherits_policy() {
        let f = Fixture::new();
        let mut request = f.request("/bin/sh -c 'mkdir .git; printf changed > missing' ");
        request
            .filesystem
            .readonly
            .extend([f.path("repo/.git"), f.path("repo/missing")]);
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert!(!PathBuf::from(f.path("repo/.git")).exists());
        assert!(!PathBuf::from(f.path("repo/missing")).exists());
    }

    #[test]
    fn real_more_specific_write_inside_readonly_parent_is_allowed() {
        let f = Fixture::new();
        std::fs::create_dir_all(f.path("repo/readonly/writable")).unwrap();
        let mut request =
            f.request("printf legal > readonly/writable/legal; printf blocked > readonly/blocked");
        request.filesystem.readonly.push(f.path("repo/readonly"));
        request
            .filesystem
            .readwrite
            .push(f.path("repo/readonly/writable"));
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(
            std::fs::read_to_string(f.path("repo/readonly/writable/legal")).unwrap(),
            "legal"
        );
        assert!(!PathBuf::from(f.path("repo/readonly/blocked")).exists());
    }

    #[test]
    fn real_protected_ancestor_cannot_be_renamed() {
        let f = Fixture::new();
        std::fs::create_dir_all(f.path("repo/ancestor/protected")).unwrap();
        std::fs::write(f.path("repo/ancestor/protected/secret"), "original").unwrap();
        let mut request = f.request("mv ancestor moved");
        request
            .filesystem
            .readonly
            .push(f.path("repo/ancestor/protected"));
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert!(PathBuf::from(f.path("repo/ancestor/protected/secret")).exists());
        assert!(!PathBuf::from(f.path("repo/moved")).exists());
    }

    #[test]
    fn explicit_symlink_workspace_binds_target_without_granting_child_escape() {
        let f = Fixture::new();
        std::fs::create_dir_all(f.path("target")).unwrap();
        std::fs::create_dir_all(f.path("outside")).unwrap();
        std::os::unix::fs::symlink(f.path("target"), f.path("repo/link")).unwrap();
        std::os::unix::fs::symlink(f.path("outside"), f.path("target/escape")).unwrap();
        let mut request = f.request("printf allowed > accepted; printf forbidden > escape/denied");
        request.cwd = f.path("repo/link");
        request.filesystem.readwrite = vec![f.path("repo/link")];
        let prepared = prepare(&request).unwrap();
        assert_eq!(prepared.cwd, f.path("target"));
        let output = f.run(&request);
        assert!(!output.status.success());
        assert_eq!(
            std::fs::read(f.path("target/accepted")).unwrap(),
            b"allowed"
        );
        assert!(!PathBuf::from(f.path("outside/denied")).exists());
    }

    #[test]
    fn explicit_symlink_workspace_keeps_readonly_and_denied_carveouts() {
        let f = Fixture::new();
        std::fs::create_dir_all(f.path("target")).unwrap();
        std::fs::write(f.path("target/readonly"), b"original").unwrap();
        std::os::unix::fs::symlink(f.path("target"), f.path("repo/link")).unwrap();
        let mut request = f.request("printf changed > readonly");
        request.cwd = f.path("repo/link");
        request.filesystem.readwrite = vec![f.path("repo/link")];
        request.filesystem.readonly = vec![f.path("repo/link/readonly")];
        assert!(!f.run(&request).status.success());
        assert_eq!(
            std::fs::read(f.path("target/readonly")).unwrap(),
            b"original"
        );
        request.filesystem.denied = vec![f.path("target")];
        assert!(matches!(
            prepare(&request),
            Err(RequestError::UnsupportedPolicy)
        ));
    }

    #[test]
    fn host_user_temp_is_opt_in_and_does_not_override_explicit_restrictions() {
        let f = Fixture::new();
        // Fixture is inside the host's per-user TMPDIR. Its sibling is not part
        // of the explicit workspace, and no global environment mutation is used.
        let target = f.path("scratch");
        let mut request = f.request(&format!("printf scratch > '{target}'"));
        assert!(!f.run(&request).status.success());
        request.filesystem.include_temp = true;
        assert!(f.run(&request).status.success());
        std::fs::remove_file(&target).unwrap();
        request.filesystem.readonly.push(target.clone());
        assert!(!f.run(&request).status.success());
        assert!(!PathBuf::from(&target).exists());
        request.filesystem.readonly.clear();
        request.filesystem.denied.push(target.clone());
        assert!(!f.run(&request).status.success());
        assert!(!PathBuf::from(&target).exists());
    }

    #[test]
    fn real_denied_path_stays_denied_through_symlink_and_platform_default() {
        let f = Fixture::new();
        std::fs::write(f.path("repo/secret"), "secret").unwrap();
        std::os::unix::fs::symlink(f.path("repo/secret"), f.path("repo/link")).unwrap();
        let mut request = f.request("cat link");
        request.filesystem.denied.push(f.path("repo/secret"));
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty());
    }
    #[test]
    fn real_explicit_restrictions_override_platform_compatibility_grants() {
        let f = Fixture::new();
        let mut request = f.request("printf blocked > /dev/null");
        request.filesystem.readonly.push("/dev/null".into());
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        request.filesystem.readonly.clear();
        request.argv[2] = "cat /bin/sh > /dev/null".into();
        request.filesystem.denied.push("/bin/sh".into());
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
    }

    #[test]
    fn real_network_deny_does_not_open_environment_proxy_but_allow_can_connect() {
        use std::io::{Read, Write};
        let f = Fixture::new();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut request=f.request(&format!("/usr/bin/curl --noproxy '*' --connect-timeout 1 --max-time 2 --silent http://{address}/"));
        let Environment::Explicit(entries) = &mut request.environment else {
            unreachable!()
        };
        entries.push(format!("HTTP_PROXY=http://{address}"));
        let denied = f.run(&request);
        assert!(!denied.status.success(), "{denied:?}");
        listener.set_nonblocking(true).unwrap();
        assert!(
            matches!(listener.accept(),Err(error) if error.kind()==std::io::ErrorKind::WouldBlock)
        );
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                            .unwrap();
                        let mut buffer = [0; 2048];
                        let _ = stream.read(&mut buffer);
                        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
                        return;
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10))
                    }
                    other => {
                        panic!("controlled listener did not receive allowed connection: {other:?}")
                    }
                }
            }
        });
        request.network = NetworkMode::Allow;
        let allowed = f.run(&request);
        server.join().unwrap();
        assert!(allowed.status.success(), "{allowed:?}");
        assert_eq!(allowed.stdout, b"ok");
    }
    #[test]
    fn real_case_variant_of_missing_readonly_metadata_stays_protected() {
        let f = Fixture::new();
        if !PathBuf::from(f.path("REPO")).is_dir() {
            return;
        }
        let mut request = f.request("mkdir .GIT && printf changed > .GIT/config");
        request.filesystem.readonly.push(f.path("repo/.git"));
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert!(!PathBuf::from(f.path("repo/.GIT")).exists());
    }

    #[test]
    fn real_literal_brackets_braces_quotes_and_unicode_paths_are_not_globs() {
        let f = Fixture::new();
        let directory = f.path("repo/[project]{中文}\"'");
        std::fs::create_dir_all(&directory).unwrap();
        let protected = PathBuf::from(&directory).join("protected");
        std::fs::write(&protected, "original").unwrap();
        let mut request = f.request("printf ok > allowed; printf changed > protected");
        request.cwd = directory.clone();
        request.filesystem.readwrite = vec![directory.clone()];
        request.filesystem.readonly = vec![protected.to_str().unwrap().to_string()];
        let output = f.run(&request);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(
            std::fs::read_to_string(PathBuf::from(directory).join("allowed")).unwrap(),
            "ok"
        );
        assert_eq!(std::fs::read_to_string(protected).unwrap(), "original");
    }
}
