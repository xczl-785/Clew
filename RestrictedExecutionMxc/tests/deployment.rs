#![cfg(windows)]
//! Explicit smoke test of a staged helper; the environment override is test-only.

use restricted_execution_mxc::{
    execution::{Execution, Snapshot},
    protocol::ExecutionFact,
    request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
};
use std::{path::Path, time::Duration};

fn run(helper: &Path, arguments: &[&str], limit: usize) -> Snapshot {
    let fixture = Path::new(env!("CARGO_BIN_EXE_mxc-fixture"));
    let directory = fixture.parent().unwrap();
    let request = ExecutionRequest {
        argv: std::iter::once(fixture.to_str().unwrap().to_owned())
            .chain(arguments.iter().map(|value| value.to_string()))
            .collect(),
        cwd: directory.to_str().unwrap().into(),
        environment: Environment::Explicit(vec![format!(
            "SystemRoot={}",
            std::env::var("SystemRoot").unwrap()
        )]),
        filesystem: FileSystemPolicy {
            readonly: vec![
                directory.to_str().unwrap().into(),
                std::env::var("SystemRoot").unwrap(),
            ],
            ..Default::default()
        },
        network: NetworkMode::Deny,
    };
    let mut execution = Execution::start(helper, &request, limit).unwrap();
    let result = execution.observe(Duration::from_secs(10)).unwrap();
    if !result.resources_reclaimed {
        let _ = execution.cancel();
        let _ = execution.observe(Duration::from_secs(5));
    }
    assert!(result.resources_reclaimed, "{result:?}");
    result
}

#[test]
#[ignore = "explicit staged helper smoke; set MXC_TEST_DEPLOYMENT_HELPER via verify-deployment.ps1"]
fn staged_helper_arguments_exit_output_and_reclamation() {
    let helper = std::env::var_os("MXC_TEST_DEPLOYMENT_HELPER")
        .expect("explicit absolute staged helper path is required; no default fallback");
    let helper = Path::new(&helper);
    assert!(helper.is_absolute() && helper.is_file());
    let arguments = ["", "space value", "quote\"", "unicode-中文", "trailing\\"];
    let echo: Vec<_> = std::iter::once("echo")
        .chain(arguments.iter().copied())
        .collect();
    let result = run(helper, &echo, 4096);
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    let text = std::str::from_utf8(&result.stdout.bytes).unwrap();
    let actual: Vec<String> = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(actual, arguments);
    let result = run(helper, &["exit-one"], 4096);
    assert_eq!(result.fact, ExecutionFact::RootExited(1), "{result:?}");
    let result = run(helper, &["flood"], 1234);
    assert_eq!(result.fact, ExecutionFact::RootExited(0), "{result:?}");
    for output in [&result.stdout, &result.stderr] {
        assert_eq!(output.bytes, vec![b'x'; 1234]);
        assert!(output.truncated && !output.read_failed);
    }
}
