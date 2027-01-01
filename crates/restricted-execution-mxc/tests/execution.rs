#![cfg(windows)]
use restricted_execution_mxc::{
    execution::Execution,
    protocol::ExecutionFact,
    request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
};
use std::{path::Path, time::Duration};

fn request(arguments: &[&str]) -> ExecutionRequest {
    let fixture = Path::new(env!("CARGO_BIN_EXE_mxc-fixture"));
    ExecutionRequest {
        argv: std::iter::once(fixture.to_str().unwrap().to_owned())
            .chain(arguments.iter().map(|v| v.to_string()))
            .collect(),
        cwd: std::env::current_dir()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned(),
        environment: Environment::Explicit(vec![
            "MXC_TEST_SENTINEL=hello".into(),
            format!("SystemRoot={}", std::env::var("SystemRoot").unwrap()),
        ]),
        filesystem: FileSystemPolicy {
            readonly: vec![
                fixture.parent().unwrap().to_str().unwrap().into(),
                std::env::var("SystemRoot").unwrap(),
            ],
            ..Default::default()
        },
        network: NetworkMode::Deny,
    }
}

#[test]
fn broken_request_pipe_preserves_authoritative_early_rejection() {
    let directory = std::env::temp_dir().join(format!(
        "mxc-early-reject-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let helper = directory.join("mxc-reject-fixture.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_mxc-fixture"), &helper).unwrap();
    let mut req = request(&["echo"]);
    req.argv.push("x".repeat(128 * 1024));
    let mut execution = Execution::start(&helper, &req, 4096).unwrap();
    let snapshot = execution.observe(Duration::from_secs(5)).unwrap();
    assert!(snapshot.resources_reclaimed, "{snapshot:?}");
    assert_eq!(
        snapshot.fact,
        ExecutionFact::NotStarted(restricted_execution_mxc::protocol::Rejection::UnsupportedPolicy)
    );
}

#[test]
#[ignore = "explicit controlled Windows process fixture; not a sandbox test"]
fn atomic_job_contains_mock_helper_and_descendant() {
    let mut execution = Execution::start(
        Path::new(env!("CARGO_BIN_EXE_mxc-fixture")),
        &request(&["echo"]),
        4096,
    )
    .unwrap();
    let result = execution.observe(Duration::from_secs(5)).unwrap();
    if !result.resources_reclaimed {
        execution.cancel().unwrap();
    }
    assert!(result.resources_reclaimed, "{result:?}");
    assert_eq!(result.fact, ExecutionFact::RootExited(1));
    assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("descendant="));
}

#[test]
#[ignore = "explicit native PSEC probe; unavailable backend is a failed gate"]
fn native_arguments_and_business_exit() {
    let mut execution = Execution::start(
        Path::new(env!("CARGO_BIN_EXE_mxc-helper")),
        &request(&["echo", "", "space value", "quote\"", "unicode-中文"]),
        4096,
    )
    .unwrap();
    let result = execution.observe(Duration::from_secs(10)).unwrap();
    if !result.resources_reclaimed {
        let _ = execution.cancel();
        let _ = execution.observe(Duration::from_secs(5));
    }
    assert!(result.resources_reclaimed, "{result:?}");
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    let output = String::from_utf8_lossy(&result.stdout.bytes);
    let echoed: Vec<String> = serde_json::from_str(output.lines().next().unwrap()).unwrap();
    assert_eq!(echoed, vec!["", "space value", "quote\"", "unicode-中文"]);
    assert!(
        output.contains("space value")
            && output.contains("unicode-中文")
            && output.contains("sentinel=hello"),
        "{output}"
    );
    let mut execution = Execution::start(
        Path::new(env!("CARGO_BIN_EXE_mxc-helper")),
        &request(&["exit-one"]),
        4096,
    )
    .unwrap();
    let result = execution.observe(Duration::from_secs(10)).unwrap();
    assert!(result.resources_reclaimed, "{result:?}");
    assert_eq!(result.fact, ExecutionFact::RootExited(1), "{result:?}");
}

fn native(
    request: &ExecutionRequest,
    limit: usize,
) -> restricted_execution_mxc::execution::Snapshot {
    let mut execution =
        Execution::start(Path::new(env!("CARGO_BIN_EXE_mxc-helper")), request, limit).unwrap();
    let result = execution.observe(Duration::from_secs(10)).unwrap();
    if !result.resources_reclaimed {
        let _ = execution.cancel();
        let _ = execution.observe(Duration::from_secs(5));
    }
    assert!(result.resources_reclaimed, "{result:?}");
    result
}

#[test]
#[ignore = "requires explicitly selected writable fixture volume via MXC_TEST_VOLUME_ROOT; creates unique root entries only"]
fn native_readonly_volume_snapshot_and_dynamic_boundaries() {
    use restricted_execution_mxc::request::ReadOnlyVolumeSnapshot;
    let volume = std::path::PathBuf::from(
        std::env::var("MXC_TEST_VOLUME_ROOT").expect("select fixture volume explicitly"),
    );
    assert!(volume.is_absolute() && volume.parent().is_none());
    let name = format!(
        "mxc-p0-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let existing = volume.join(&name);
    let late = volume.join(format!("{name}-late"));
    let direct = volume.join(format!("{name}.txt"));
    // Only newly created, unique fixture paths are owned by this test.
    std::fs::create_dir(&existing).unwrap();
    struct Cleanup(Vec<std::path::PathBuf>);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for p in &self.0 {
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(p);
                } else {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
    let _cleanup = Cleanup(vec![existing.clone(), late.clone(), direct.clone()]);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&direct)
        .unwrap();
    let workspace = existing.join("workspace");
    let protected = workspace.join(".codex");
    let denied = workspace.join("denied");
    std::fs::create_dir_all(&protected).unwrap();
    std::fs::create_dir(&denied).unwrap();
    let readable = protected.join("data");
    let secret = denied.join("data");
    std::fs::write(&readable, b"original").unwrap();
    std::fs::write(&secret, b"secret").unwrap();
    let marker = existing.join("ready");
    let new_descendant = existing.join("new-descendant");
    let new_root_file = late.join("data");
    let mut req = request(&[
        "snapshot-read",
        marker.to_str().unwrap(),
        volume.to_str().unwrap(),
        direct.to_str().unwrap(),
        readable.to_str().unwrap(),
        secret.to_str().unwrap(),
        new_descendant.to_str().unwrap(),
        new_root_file.to_str().unwrap(),
    ]);
    req.filesystem.readonly_volume_snapshot = Some(ReadOnlyVolumeSnapshot {
        policy_cwd: workspace.to_str().unwrap().into(),
    });
    req.filesystem
        .readwrite
        .push(workspace.to_str().unwrap().into());
    req.filesystem
        .readonly
        .push(protected.to_str().unwrap().into());
    req.filesystem.denied.push(denied.to_str().unwrap().into());
    let mut execution =
        Execution::start(Path::new(env!("CARGO_BIN_EXE_mxc-helper")), &req, 4096).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let state = execution.observe(Duration::from_millis(20)).unwrap();
        if String::from_utf8_lossy(&state.stdout.bytes).contains("snapshot-ready") {
            break;
        }
        assert!(
            !state.resources_reclaimed && std::time::Instant::now() < deadline,
            "{state:?}"
        );
    }
    std::fs::write(&new_descendant, b"late child").unwrap();
    std::fs::create_dir(&late).unwrap();
    std::fs::write(&new_root_file, b"late root").unwrap();
    std::fs::write(&marker, b"ready").unwrap();
    let result = execution.observe(Duration::from_secs(10)).unwrap();
    assert!(result.resources_reclaimed, "{result:?}");
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    let output = String::from_utf8_lossy(&result.stdout.bytes);
    for expected in [
        "root-list=true",
        "read-0=true",
        "read-1=true",
        "read-2=false",
        "read-3=true",
        "write-last=false",
    ] {
        assert!(output.contains(expected), "{output}");
    }
    // The fixed upstream comment says root grants are nonrecursive. On our
    // PSEC host root-only grants also read late root entries. Record, do not
    // promise denial (or dynamic availability) across Windows versions.
    println!("volume snapshot dynamic observation: {output}");
    req.argv = vec![
        env!("CARGO_BIN_EXE_mxc-fixture").into(),
        "read".into(),
        new_root_file.to_str().unwrap().into(),
    ];
    assert_eq!(native(&req, 4096).fact, ExecutionFact::RootExited(0));
    for (path, code) in [
        (workspace.join("allowed"), 0),
        (readable, 17),
        (secret, 17),
        (direct.clone(), 17),
    ] {
        req.argv = vec![
            env!("CARGO_BIN_EXE_mxc-fixture").into(),
            "write".into(),
            path.to_str().unwrap().into(),
        ];
        assert_eq!(
            native(&req, 4096).fact,
            ExecutionFact::RootExited(code),
            "{}",
            path.display()
        );
    }
    // Generated reads must not downgrade an explicitly writable object alias.
    let alias = workspace.join("explicit-alias");
    std::fs::hard_link(&direct, &alias).unwrap();
    req.filesystem
        .readwrite
        .push(alias.to_str().unwrap().into());
    req.argv = vec![
        env!("CARGO_BIN_EXE_mxc-fixture").into(),
        "write".into(),
        alias.to_str().unwrap().into(),
    ];
    assert_eq!(native(&req, 4096).fact, ExecutionFact::RootExited(0));
    // An explicitly read-only alias is authoritative before generated grants.
    req.filesystem
        .readonly
        .push(direct.to_str().unwrap().into());
    assert_eq!(native(&req, 4096).fact, ExecutionFact::RootExited(17));
    req.filesystem.readonly.pop();
    req.filesystem.denied.push(direct.to_str().unwrap().into());
    req.argv[1] = "read".into();
    assert_eq!(native(&req, 4096).fact, ExecutionFact::RootExited(18));
    let junction = workspace.join("junction");
    use std::os::windows::process::CommandExt;
    let junction_result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&denied)
        .creation_flags(0x08000000)
        .output()
        .unwrap();
    assert!(
        junction_result.status.success(),
        "junction fixture creation failed"
    );
    req.argv[2] = junction.join("data").to_str().unwrap().into();
    let through_junction = native(&req, 4096);
    std::fs::remove_dir(&junction).unwrap();
    assert_eq!(through_junction.fact, ExecutionFact::RootExited(18));
}

#[test]
#[ignore = "diagnostic native root-only request; explicit MXC_TEST_VOLUME_ROOT required"]
fn native_root_only_dynamic_diagnostic() {
    use std::io::BufRead;
    use wxc_common::logger::{Logger, Mode};
    use wxc_common::sandbox_process::{SandboxBackend, StdioMode};
    let volume = std::path::PathBuf::from(std::env::var("MXC_TEST_VOLUME_ROOT").unwrap());
    assert!(volume.is_absolute() && volume.parent().is_none());
    let name = format!(
        "mxc-p0-diagnostic-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let late = volume.join(&name);
    let marker = std::env::current_dir()
        .unwrap()
        .join("local/test-fixtures")
        .join(&name);
    let data = late.join("data");
    let req = request(&[
        "snapshot-read",
        marker.to_str().unwrap(),
        volume.to_str().unwrap(),
        data.to_str().unwrap(),
    ]);
    let mut native = restricted_execution_mxc::helper_backend::to_native(&req).unwrap();
    native
        .policy
        .readonly_paths
        .push(volume.to_str().unwrap().into());
    native
        .policy
        .readonly_paths
        .push(marker.parent().unwrap().to_str().unwrap().into());
    assert!(!late.exists());
    let mut child = appcontainer_common::base_container_runner::BaseContainerRunner::new()
        .spawn(&native, &mut Logger::new(Mode::Buffer), StdioMode::Pipes)
        .unwrap();
    let mut reader = std::io::BufReader::new(child.take_stdout().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.contains("snapshot-ready"));
    std::fs::create_dir(&late).unwrap();
    std::fs::write(&data, b"late").unwrap();
    std::fs::write(&marker, b"ready").unwrap();
    let code = child.wait().unwrap();
    let mut output = String::new();
    std::io::Read::read_to_string(&mut reader, &mut output).unwrap();
    std::fs::remove_file(&data).unwrap();
    std::fs::remove_dir(&late).unwrap();
    std::fs::remove_file(&marker).unwrap();
    assert_eq!(code, 0);
    assert!(output.contains("write-last=false"), "{output}");
    println!("root-only: {output}");
}

#[test]
#[ignore = "explicit native PSEC lifecycle and bounded output fixtures"]
fn native_output_cancel_timeout_and_descendant_cleanup() {
    let result = native(&request(&["flood"]), 1234);
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    for output in [&result.stdout, &result.stderr] {
        assert_eq!(output.bytes.len(), 1234);
        assert!(output.truncated && !output.read_failed);
    }
    let result = native(&request(&["tree"]), 4096);
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("descendant="));
    for timeout in [false, true] {
        let mut execution = Execution::start(
            Path::new(env!("CARGO_BIN_EXE_mxc-helper")),
            &request(&["hold"]),
            4096,
        )
        .unwrap();
        let first = execution.observe(Duration::from_millis(500)).unwrap();
        assert_eq!(
            first.fact,
            ExecutionFact::Unknown {
                started_observed: true
            },
            "{first:?}"
        );
        assert!(!first.resources_reclaimed);
        if timeout {
            execution.timeout().unwrap();
        } else {
            execution.cancel().unwrap();
        }
        let final_result = execution.observe(Duration::from_secs(5)).unwrap();
        assert!(final_result.resources_reclaimed, "{final_result:?}");
        assert_eq!(
            final_result.stop_reason,
            Some(if timeout {
                restricted_execution_mxc::execution::StopReason::TimedOut
            } else {
                restricted_execution_mxc::execution::StopReason::Cancelled
            })
        );
    }
}

#[test]
#[ignore = "explicit native PSEC writes only in local/test-fixtures"]
fn native_file_restrictions_preserve_prior_side_effects() {
    let root = std::env::current_dir()
        .unwrap()
        .join("local/test-fixtures")
        .join(format!(
            "files-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    let readonly = root.join("readonly");
    let denied = root.join("denied");
    std::fs::create_dir_all(&readonly).unwrap();
    std::fs::create_dir_all(&denied).unwrap();
    for forbidden in [&readonly, &denied] {
        let allowed_file = root.join(if forbidden == &readonly {
            "first-readonly.txt"
        } else {
            "first-denied.txt"
        });
        let forbidden_file = forbidden.join("never.txt");
        std::fs::write(&forbidden_file, b"original").unwrap();
        let mut request = request(&[
            "write",
            allowed_file.to_str().unwrap(),
            forbidden_file.to_str().unwrap(),
        ]);
        request.cwd = root.to_str().unwrap().into();
        request
            .filesystem
            .readwrite
            .push(root.to_str().unwrap().into());
        request
            .filesystem
            .readonly
            .push(readonly.to_str().unwrap().into());
        request
            .filesystem
            .denied
            .push(denied.to_str().unwrap().into());
        let result = native(&request, 4096);
        assert_eq!(result.fact, ExecutionFact::RootExited(17), "{result:?}");
        assert_eq!(std::fs::read(&allowed_file).unwrap(), b"fixture");
        assert_eq!(std::fs::read(&forbidden_file).unwrap(), b"original");
        assert!(
            String::from_utf8_lossy(&result.stdout.bytes).contains("denied:PermissionDenied"),
            "{result:?}"
        );
        request.argv = vec![
            env!("CARGO_BIN_EXE_mxc-fixture").into(),
            "read".into(),
            forbidden_file.to_str().unwrap().into(),
        ];
        let read = native(&request, 4096);
        if forbidden == &readonly {
            assert_eq!(read.fact, ExecutionFact::RootExited(0), "{read:?}");
            assert!(String::from_utf8_lossy(&read.stdout.bytes).contains("read:original"));
        } else {
            assert_eq!(read.fact, ExecutionFact::RootExited(18), "{read:?}");
            assert!(
                String::from_utf8_lossy(&read.stdout.bytes).contains("read-error:PermissionDenied")
            );
        }
        request.argv = vec![
            env!("CARGO_BIN_EXE_mxc-fixture").into(),
            "child-write".into(),
            forbidden_file.to_str().unwrap().into(),
        ];
        let child = native(&request, 4096);
        assert_eq!(child.fact, ExecutionFact::RootExited(17), "{child:?}");
        assert_eq!(std::fs::read(&forbidden_file).unwrap(), b"original");
    }
}

#[test]
#[ignore = "explicit native PSEC network test against controlled loopback only"]
fn native_loopback_network_modes() {
    for bind in ["127.0.0.1:0", "[::1]:0"] {
        let listener = std::net::TcpListener::bind(bind).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        for mode in [
            NetworkMode::HostLoopback,
            NetworkMode::Allow,
            NetworkMode::Deny,
        ] {
            let mut request = request(&["connect", &address]);
            request.network = mode;
            let result = native(&request, 4096);
            assert_eq!(
                result.fact,
                ExecutionFact::RootExited(if mode == NetworkMode::Deny { 19 } else { 0 }),
                "{mode:?}: {result:?}"
            );
        }
    }
}

#[test]
#[ignore = "explicit local nonloopback fixture; set MXC_TEST_NONLOOPBACK_ADDRESS to an existing host IPv4 address"]
fn native_host_interface_network_modes() {
    // This endpoint is on the same host even though its address is not 127/8.
    // MXC hostLoopback grants host connectivity; this is not external egress.
    // Missing host configuration is a failed invocation, never a passing skip.
    // Binding proves this is a local endpoint, not an arbitrary external target.
    let ip: std::net::Ipv4Addr = std::env::var("MXC_TEST_NONLOOPBACK_ADDRESS")
        .expect("supply an existing local nonloopback IPv4 address")
        .parse()
        .expect("fixture requires an IPv4 address");
    assert!(!ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast());
    let listener = std::net::TcpListener::bind((ip, 0)).expect("address must belong to this host");
    let address = listener.local_addr().unwrap();
    // Establish endpoint availability before interpreting a restricted failure.
    let baseline = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
    drop(baseline);
    for mode in [
        NetworkMode::Allow,
        NetworkMode::Deny,
        NetworkMode::HostLoopback,
    ] {
        let mut request = request(&["connect", &address.to_string()]);
        request.network = mode;
        let result = native(&request, 4096);
        // RootExited proves that the bounded fixture ran and returned its socket
        // outcome. A backend launch refusal must not count as a blocked socket.
        assert_eq!(
            result.fact,
            ExecutionFact::RootExited(if mode == NetworkMode::Deny { 19 } else { 0 }),
            "{mode:?}: {result:?}"
        );
    }
}

#[test]
#[ignore = "explicit native PSEC outside-grant and explicit alias conflict fixture"]
fn native_outside_grant_and_explicit_alias_conflict() {
    let base = std::env::current_dir()
        .unwrap()
        .join("local/test-fixtures")
        .join(format!(
            "aliases-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    let allowed = base.join("allowed");
    let outside = base.join("outside");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("existing.txt");
    std::fs::write(&secret, b"original").unwrap();
    let mut request = request(&["write", secret.to_str().unwrap()]);
    request.cwd = allowed.to_str().unwrap().into();
    request
        .filesystem
        .readwrite
        .push(allowed.to_str().unwrap().into());
    let result = native(&request, 4096);
    assert_eq!(result.fact, ExecutionFact::RootExited(17), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("PermissionDenied"));
    assert_eq!(std::fs::read(&secret).unwrap(), b"original");

    // Explicit policy entries for the same object must use the strictest intent.
    let alias = allowed.join("alias.txt");
    std::fs::hard_link(&secret, &alias).unwrap();
    request
        .filesystem
        .readwrite
        .push(alias.to_str().unwrap().into());
    request
        .filesystem
        .denied
        .push(secret.to_str().unwrap().into());
    request.argv = vec![
        env!("CARGO_BIN_EXE_mxc-fixture").into(),
        "read".into(),
        alias.to_str().unwrap().into(),
    ];
    let result = native(&request, 4096);
    assert_eq!(result.fact, ExecutionFact::RootExited(18), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("PermissionDenied"));
}

#[test]
#[ignore = "explicit native PSEC case and extended-path fixture"]
fn native_readonly_file_path_spellings() {
    let root = std::env::current_dir()
        .unwrap()
        .join("local/test-fixtures")
        .join(format!(
            "spellings-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("MixedCase.txt");
    std::fs::write(&file, b"original").unwrap();
    let ordinary = file.to_str().unwrap().to_owned();
    let extended = std::fs::canonicalize(&file)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    for spelling in [ordinary.clone(), ordinary.to_uppercase(), extended] {
        let mut policy = request(&["read", &spelling]);
        policy.cwd = root.to_str().unwrap().into();
        policy.filesystem.readonly.push(spelling.clone());
        let result = native(&policy, 4096);
        assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("read:original"));
        policy.argv[1] = "write".into();
        let result = native(&policy, 4096);
        assert_eq!(result.fact, ExecutionFact::RootExited(17), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout.bytes).contains("PermissionDenied"));
        assert_eq!(std::fs::read(&file).unwrap(), b"original");
    }
}
