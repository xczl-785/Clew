use permission_sandbox_lab::{config, rule_store::MemoryRuleStore, *};
#[path = "support/scenarios.rs"]
mod scenarios;

fn loaded(name: &str) -> config::Experiment {
    config::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("configs/{name}.toml")),
    )
    .unwrap()
}

fn explicit_scopes(mut scenario: Scenario) -> Scenario {
    // TOML uses one explicit form instead of exposing legacy approval shorthand.
    for review in &mut scenario.reviewer {
        review.decision = match &review.decision {
            ApprovalDecision::ApproveTurn(resources) => ApprovalDecision::Approve {
                resources: resources.clone(),
                resource_scope: GrantScope::Turn,
                command_scope: GrantScope::Turn,
            },
            ApprovalDecision::ApproveSessionResources(resources) => ApprovalDecision::Approve {
                resources: resources.clone(),
                resource_scope: GrantScope::Session,
                command_scope: GrantScope::Turn,
            },
            other => other.clone(),
        };
    }
    scenario
}

#[test]
fn migrated_examples_have_identical_events_results_and_file_bytes() {
    for (name, legacy) in [
        ("turn-grants", scenarios::turn_grants()),
        ("session-grants", scenarios::session_grants()),
        ("command-session", scenarios::command_session()),
        ("partial-failure", scenarios::partial_failure()),
        ("recovery", scenarios::verified_recovery()),
        ("recovery-bad-artifact", scenarios::bad_artifact()),
        ("recovery-disk-full", scenarios::disk_full()),
    ] {
        let expected = ScenarioRunner.run(&explicit_scopes(legacy)).unwrap();
        let actual = ScenarioRunner.run(&loaded(name).scenario).unwrap();
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{name}");
    }
    let mut old_store = MemoryRuleStore::default();
    let mut new_store = MemoryRuleStore::default();
    for (name, legacy) in [
        ("persistent-save", scenarios::persistent_save()),
        ("persistent-reload", scenarios::persistent_reload()),
    ] {
        let expected = ScenarioRunner
            .run_with_rule_store(&legacy, &mut old_store)
            .unwrap();
        let actual = ScenarioRunner
            .run_with_rule_store(&loaded(name).scenario, &mut new_store)
            .unwrap();
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{name}");
        assert_eq!(old_store.0, new_store.0);
    }
}

#[test]
fn invalid_configuration_is_rejected_before_runtime() {
    let input = config::STARTER;
    for (text, expected) in [
        (input.replace("version = 1", "version = 2"), "version"),
        (
            input.replace("network = false", "netwrok = false"),
            "netwrok",
        ),
        (
            input.replace("default = \"allow\"", "default = \"alow\""),
            "alow",
        ),
        (
            input.replace("command = \"copy\"", "command = \"missing\""),
            "missing",
        ),
        (input.replace("op = \"copy\"", "op = \"shell\""), "shell"),
        (
            input.replace("from = \"/input/message\"", "from = \"/input/../message\""),
            "commands.copy",
        ),
        (
            input.replace("calls = [{ command = \"copy\" }]", "calls = []"),
            "calls",
        ),
        (
            input.replace("version = 1", "version = 1\nrule_store = \"../real.rules\""),
            "rule_store",
        ),
        (
            input.replace(
                "command = \"copy\" }",
                "command = \"copy\", fault = { kind = \"before_operation\", operation = 0 } }",
            ),
            "fault.operation",
        ),
        (
            input.replace("write = [\"/output\"]", "write = [\"/output\""),
            "TOML",
        ),
    ] {
        let error = config::parse(&text).unwrap_err();
        assert!(error.contains(expected), "expected {expected}, got {error}");
    }
}

#[test]
fn arbitrary_bytes_and_all_operations_can_be_configured() {
    let input = r#"
version = 1
approval_policy = "never"
[profile]
write = ["/scratch"]
network = true
[policy]
default = "allow"
[files]
"/scratch/source" = [0, 255, 10]
[commands.all]
operations = [
 { op = "read", path = "/scratch/source" },
 { op = "write", path = "/scratch/new", content = "中文" },
 { op = "append", path = "/scratch/new", content = [0, 255] },
 { op = "copy", from = "/scratch/new", to = "/scratch/copy" },
 { op = "network", host = "example.invalid" },
]
[[turns]]
calls = [{ command = "all" }]
"#;
    let report = ScenarioRunner
        .run(&config::parse(input).unwrap().scenario)
        .unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::Success);
    let mut expected = "中文".as_bytes().to_vec();
    expected.extend([0, 255]);
    assert_eq!(report.final_files["/scratch/copy"], expected);
    assert_eq!(report.final_files["/scratch/source"], [0, 255, 10]);
}

#[test]
fn strict_rules_and_approval_keys_survive_named_reference_resolution() {
    let mut input = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("configs/command-session.toml"),
    )
    .unwrap();
    let parsed = config::parse(&input).unwrap();
    let mut duplicate = parsed.scenario.turns[0][0].clone();
    duplicate.reason = "different display name".into();
    assert_eq!(
        CommandApprovalKey::for_call(&duplicate),
        CommandApprovalKey::for_call(&parsed.scenario.turns[0][0])
    );
    input.push_str("\n[[reviewers]]\ncommand = \"save\"\nrequested = { write = [\"/data\"] }\nanswer = { decision = \"deny\" }\n");
    assert!(
        config::parse(&input)
            .unwrap_err()
            .contains("duplicate reviewer")
    );
    let rules = config::STARTER.replace(
        "version = 1",
        "version = 1\nrules = [{ command = \"copy\", operations = [1], decision = \"forbidden\" }]",
    );
    let parsed = config::parse(&rules).unwrap();
    let report = ScenarioRunner
        .run_with_rule_store(&parsed.scenario, &mut MemoryRuleStore(parsed.rules))
        .unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::PolicyDenied);
    assert!(report.calls[0].identity.attempt.is_none());
}

#[test]
fn starter_creation_preserves_existing_files_and_reads_utf8_bom() {
    let path = std::env::temp_dir().join(format!(
        "permission-config-init-{}.toml",
        std::process::id()
    ));
    config::initialize(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    assert!(config::initialize(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(config::load(&path).is_ok());
    assert!(config::parse(&format!("\u{feff}{}", config::STARTER)).is_ok());
    std::fs::remove_file(path).unwrap();
}
