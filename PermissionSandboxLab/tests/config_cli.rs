use std::process::Command;

const INPUT: &str = r#"
version = 1
name = "editable-copy"
approval_policy = "on_request"
[profile]
read = ["/input"]
write = ["/output"]
[policy]
default = "allow"
[files]
"/input/message" = "hello from configuration"
[commands.copy]
operations = [{ op = "copy", from = "/input/message", to = "/output/message" }]
[[turns]]
calls = [{ command = "copy" }]
"#;

#[test]
fn editing_configuration_changes_execution_without_changing_code() {
    let folder = std::env::temp_dir().join(format!("permission-config-cli-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("scenario.toml");
    let run = |text: &str| {
        std::fs::write(&path, text).unwrap();
        Command::new(env!("CARGO_BIN_EXE_permission-sandbox-lab"))
            .arg(&path)
            .output()
            .unwrap()
    };
    let success = run(INPUT);
    assert!(
        success.status.success(),
        "{}",
        String::from_utf8_lossy(&success.stderr)
    );
    assert!(String::from_utf8_lossy(&success.stdout).contains("Success"));
    let denied = run(&INPUT.replace("write = [\"/output\"]", "write = []"));
    assert!(denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stdout).contains("SandboxDenied"));
    let typo = run(&INPUT.replace("write =", "wriet ="));
    assert_eq!(typo.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&typo.stderr).contains("wriet"));
    assert!(!String::from_utf8_lossy(&typo.stdout).contains("AttemptStarted"));
    std::fs::remove_dir_all(folder).unwrap();
}
