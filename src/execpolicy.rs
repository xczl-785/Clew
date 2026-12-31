//! Explicit user-owned command rules. This module never runs a checked command.
//! Rule semantics use the pinned Codex parser/matcher; IO and lifecycle belong to Clew.
pub use clew_execpolicy::Decision;
use clew_execpolicy::{MatchOptions, Policy, PolicyParser, PrefixRule, RuleMatch};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleView {
    pub id: String,
    pub source: String,
    pub pattern: Vec<Vec<String>>,
    pub decision: Decision,
    pub justification: Option<String>,
    pub enabled: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct PolicySnapshot {
    pub rules: Vec<RuleView>,
    pub diagnostics: Vec<String>,
    pub revision: String,
    #[serde(skip)]
    policy: Policy,
}
#[derive(Debug, Default, Serialize, Deserialize)]
struct Management {
    #[serde(default)]
    disabled: BTreeSet<String>,
    #[serde(default)]
    revoked: BTreeSet<String>,
}
#[derive(Debug, Clone)]
pub struct PolicyStore {
    directory: PathBuf,
}

fn digest(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
fn row(source: &Path, rule: &PrefixRule) -> RuleView {
    let pattern = std::iter::once(vec![rule.pattern.first.to_string()])
        .chain(rule.pattern.rest.iter().map(|v| v.alternatives().to_vec()))
        .collect();
    let source = source.to_string_lossy().into_owned();
    let id = digest(format!("{source}\n{rule:?}").as_bytes());
    RuleView {
        id,
        source,
        pattern,
        decision: rule.decision,
        justification: rule.justification.clone(),
        enabled: true,
    }
}
impl PolicyStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }
    pub fn path(&self) -> &Path {
        &self.directory
    }
    pub fn snapshot(&self) -> PolicySnapshot {
        let mut paths = Vec::new();
        let mut diagnostics = Vec::new();
        match fs::read_dir(&self.directory) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(e) if e.path().extension().is_some_and(|x| x == "rules") => {
                            paths.push(e.path())
                        }
                        Ok(_) => (),
                        Err(e) => diagnostics.push(e.to_string()),
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => diagnostics.push(format!("{}: {e}", self.directory.display())),
        }
        paths.sort();
        self.load_paths(&paths, diagnostics)
    }
    pub fn load_paths(&self, paths: &[PathBuf], mut diagnostics: Vec<String>) -> PolicySnapshot {
        let state_path = self.directory.join("management.json");
        let state_bytes = fs::read(&state_path);
        let (state, state_valid) = match &state_bytes {
            Ok(bytes) => match serde_json::from_slice::<Management>(bytes) {
                Ok(s) => (s, true),
                Err(e) => {
                    diagnostics.push(format!(
                        "{}: {e}; allow rules suspended until repaired",
                        state_path.display()
                    ));
                    (Management::default(), false)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Management::default(), true),
            Err(e) => {
                diagnostics.push(format!(
                    "{}: {e}; allow rules suspended until readable",
                    state_path.display()
                ));
                (Management::default(), false)
            }
        };
        let mut revision = state_bytes.unwrap_or_default();
        let mut policy = Policy::empty();
        let mut rules = Vec::new();
        for path in paths {
            revision.extend_from_slice(path.to_string_lossy().as_bytes());
            let text = match fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => {
                    diagnostics.push(format!("{}: {e}", path.display()));
                    continue;
                }
            };
            revision.extend_from_slice(text.as_bytes());
            let mut parser = PolicyParser::new();
            if let Err(e) = parser.parse(&path.to_string_lossy(), &text) {
                diagnostics.push(format!("{}: {e}", path.display()));
                continue;
            }
            let parsed = parser.build();
            let filtered = parsed.filter_prefix_rules(|rule| {
                let mut view = row(path, rule);
                view.enabled = !state.disabled.contains(&view.id)
                    && !state.revoked.contains(&view.id)
                    && (state_valid || rule.decision != Decision::Allow);
                let enabled = view.enabled;
                if !state.revoked.contains(&view.id) {
                    rules.push(view);
                }
                enabled
            });
            policy = policy.merge_overlay(&filtered);
        }
        rules.sort_by(|a, b| a.source.cmp(&b.source).then(a.id.cmp(&b.id)));
        PolicySnapshot {
            rules,
            diagnostics,
            revision: digest(&revision),
            policy,
        }
    }
    fn transaction(
        &self,
        name: &str,
        edit: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
        // Same OS file-lock + sync + atomic replace contract as ConfigStore.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(".lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "rules are being edited by another instance; retry".to_string())?;
        let target = self.directory.join(name);
        if fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err("rule write target is a symlink; edit its source explicitly".into());
        }
        let old = match fs::read(&target) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        let body = edit(&old)?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|e| e.to_string())?;
        temporary
            .write_all(&body)
            .and_then(|_| temporary.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        crate::state_files::replace(temporary.path(), &target).map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn save_prefix(&self, prefix: &[String]) -> Result<(), String> {
        if !valid_persistent_prefix(prefix) {
            return Err("prefix is empty or too broad for persistent approval".into());
        }
        // A revoked declaration may still be in an authored Starlark program.
        // Re-authorizing that exact declaration changes only its management entry.
        let path = self.directory.join("default.rules");
        if let Ok(text) = fs::read_to_string(&path) {
            let mut parser = PolicyParser::new();
            if parser.parse("default.rules", &text).is_ok() {
                let policy = parser.build();
                let expected: Vec<Vec<String>> = prefix.iter().cloned().map(|s| vec![s]).collect();
                for entries in policy.rules().iter_all().map(|(_, v)| v) {
                    for rule in entries {
                        if let Some(rule) = rule.as_any().downcast_ref::<PrefixRule>() {
                            let view = row(&path, rule);
                            if view.pattern == expected && view.decision == Decision::Allow {
                                return self.transaction("management.json", |old| {
                                    let mut state: Management = if old.is_empty() {
                                        Management::default()
                                    } else {
                                        serde_json::from_slice(old).map_err(|e| e.to_string())?
                                    };
                                    state.disabled.remove(&view.id);
                                    state.revoked.remove(&view.id);
                                    serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())
                                });
                            }
                        }
                    }
                }
            }
        }
        self.transaction("default.rules", |old| {
            let mut text = String::from_utf8(old.to_vec())
                .map_err(|_| "default.rules is not UTF-8; repair before appending".to_string())?;
            let mut parser = PolicyParser::new();
            parser
                .parse("default.rules", &text)
                .map_err(|e| format!("default.rules must be repaired before appending: {e}"))?;
            text.push_str(&format!(
                "\nprefix_rule(pattern={}, decision=\"allow\")\n",
                serde_json::to_string(prefix).unwrap()
            ));
            Ok(text.into_bytes())
        })
    }
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.edit_state(id, |state| {
            state.revoked.remove(id);
            if enabled {
                state.disabled.remove(id);
            } else {
                state.disabled.insert(id.into());
            }
        })
    }
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.edit_state(id, |state| {
            state.disabled.remove(id);
            state.revoked.insert(id.into());
        })
    }
    fn edit_state(&self, id: &str, edit: impl FnOnce(&mut Management)) -> Result<(), String> {
        if !self.snapshot().rules.iter().any(|r| r.id == id) {
            return Err("rule changed or no longer exists; refresh the list".into());
        }
        self.transaction("management.json", |old| {
            let mut state = if old.is_empty() {
                Management::default()
            } else {
                serde_json::from_slice(old).map_err(|e| e.to_string())?
            };
            edit(&mut state);
            serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())
        })
    }
}
impl PolicySnapshot {
    pub fn evaluate(&self, argv: &[String], fallback: Decision) -> clew_execpolicy::Evaluation {
        self.policy.check_with_options(
            argv,
            &|_| fallback,
            &MatchOptions {
                resolve_host_executables: true,
            },
        )
    }
}

pub fn valid_persistent_prefix(prefix: &[String]) -> bool {
    let Some(first) = prefix.first() else {
        return false;
    };
    if prefix
        .iter()
        .any(|s| s.is_empty() || s.contains('\0') || s.contains('\n'))
    {
        return false;
    }
    let basename = first
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(first)
        .trim_end_matches(".exe")
        .to_ascii_lowercase();
    if matches!(basename.as_str(), "eval" | "env" | "sudo" | "cmd") {
        return false;
    }
    if matches!(
        basename.as_str(),
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "ksh"
            | "powershell"
            | "pwsh"
            | "python"
            | "python3"
            | "node"
            | "ruby"
            | "perl"
    ) {
        let Some(argument) = prefix.get(1) else {
            return false;
        };
        if matches!(
            argument.to_ascii_lowercase().as_str(),
            "-m" | "-file" | "--file"
        ) {
            return prefix
                .get(2)
                .is_some_and(|s| !s.starts_with('-') && s != "-");
        }
        // Concrete script path is a meaningful user authorization. Code-string
        // switches (-c/-e/--eval) and bare interpreter prefixes are not.
        return !argument.starts_with('-') && argument != "-";
    }
    prefix.len() >= 2 || matches!(basename.as_str(), "pytest" | "cargo-nextest")
}

/// The suggestion is host-derived and only usable after a human chooses it.
pub fn suggested_prefix(command: &str, windows: bool) -> Option<Vec<String>> {
    let commands = segments(command, windows);
    if commands.len() != 1 || !commands[0].literal {
        return None;
    }
    let argv = &commands[0].argv;
    let count = if argv.first().is_some_and(|s| s == "pytest") {
        1
    } else if argv
        .get(1)
        .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "-m" | "-file" | "--file"))
    {
        3
    } else {
        2
    };
    let prefix = argv.get(..count)?.to_vec();
    valid_persistent_prefix(&prefix).then_some(prefix)
}
#[derive(Debug, Clone, Serialize)]
pub struct CommandSegment {
    pub argv: Vec<String>,
    pub source: String,
    pub literal: bool,
}
/// Traverse the shell CST, including substitutions and control-flow bodies.
/// Unknown/dynamic expressions retain fallback; they never receive an allow proof.
pub fn segments(command: &str, windows: bool) -> Vec<CommandSegment> {
    segments_at(command, windows, 0)
}
fn segments_at(command: &str, windows: bool, depth: usize) -> Vec<CommandSegment> {
    if depth > 8 {
        return vec![CommandSegment {
            argv: vec![command.into()],
            source: command.into(),
            literal: false,
        }];
    }
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&if windows {
            tree_sitter_powershell::LANGUAGE.into()
        } else {
            tree_sitter_bash::LANGUAGE.into()
        })
        .expect("bundled shell grammar");
    let Some(tree) = parser.parse(command, None) else {
        return vec![CommandSegment {
            argv: vec![command.into()],
            source: command.into(),
            literal: false,
        }];
    };
    let mut result = Vec::new();
    let mut pending = vec![tree.root_node()];
    while let Some(node) = pending.pop() {
        if node.kind() == "command" {
            let source = &command[node.byte_range()];
            let mut argv = crate::tools::command_policy::words(
                source,
                if windows {
                    crate::tools::command_policy::CommandPlatform::PowerShell
                } else {
                    crate::tools::command_policy::CommandPlatform::Posix
                },
            );
            if !windows {
                let assignments = argv
                    .iter()
                    .take_while(|a| {
                        a.split_once('=').is_some_and(|(name, _)| {
                            !name.is_empty()
                                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        })
                    })
                    .count();
                argv.drain(..assignments);
            }
            // These forms may change argv at runtime. Still visit their nested commands.
            let literal = !tree.root_node().has_error()
                && literal_arguments(source, windows)
                && !argv.is_empty();
            let name = argv
                .first()
                .map(|s| {
                    s.rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(s)
                        .trim_end_matches(".exe")
                        .to_ascii_lowercase()
                })
                .unwrap_or_default();
            let script = if matches!(name.as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh") {
                argv.iter()
                    .position(|s| matches!(s.as_str(), "-c" | "-lc" | "-cl"))
                    .and_then(|i| argv.get(i + 1))
                    .map(|s| (s.clone(), false))
            } else if matches!(name.as_str(), "powershell" | "pwsh" | "cmd") {
                argv.iter()
                    .position(|s| {
                        matches!(
                            s.to_ascii_lowercase().as_str(),
                            "-c" | "-command" | "/c" | "/r"
                        )
                    })
                    .map(|i| (argv[i + 1..].join(" "), name != "cmd"))
            } else {
                None
            };
            if let Some((script, child_windows)) = script {
                result.extend(segments_at(&script, child_windows, depth + 1));
            }
            if literal && matches!(name.as_str(), "env" | "sudo") {
                let mut i = 1;
                while i < argv.len() {
                    if matches!(argv[i].as_str(), "-u" | "-g" | "--user" | "--group") {
                        i += 2;
                        continue;
                    }
                    if argv[i].contains('=')
                        || matches!(
                            argv[i].as_str(),
                            "-i" | "--ignore-environment" | "-n" | "-E" | "-H" | "--"
                        )
                    {
                        i += 1;
                        continue;
                    }
                    let child = argv[i..]
                        .iter()
                        .map(|a| format!("'{}'", a.replace('\'', "'\\''")))
                        .collect::<Vec<_>>()
                        .join(" ");
                    result.extend(segments_at(&child, windows, depth + 1));
                    break;
                }
            }
            result.push(CommandSegment {
                argv,
                source: source.into(),
                literal,
            });
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    if result.is_empty() {
        result.push(CommandSegment {
            argv: vec![command.into()],
            source: command.into(),
            literal: false,
        });
    }
    result
}
fn literal_arguments(source: &str, windows: bool) -> bool {
    let mut quote = None;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if quote == Some('\'') {
            if c == '\'' {
                if windows && chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    quote = None;
                }
            }
            continue;
        }
        if c == if windows { '`' } else { '\\' } {
            chars.next();
            continue;
        }
        if c == '"' {
            quote = if quote == Some('"') { None } else { Some('"') };
            continue;
        }
        if quote.is_none() && c == '\'' {
            quote = Some(c);
            continue;
        }
        if c == '$'
            || (!windows && c == '`')
            || (quote.is_none() && matches!(c, '*' | '?' | '[' | '{' | '~'))
        {
            return false;
        }
    }
    quote.is_none()
}
#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub decision: Decision,
    pub matched_rules: Vec<RuleMatch>,
    pub segments: Vec<CommandSegment>,
    pub diagnostics: Vec<String>,
}
pub fn check_shell(
    snapshot: &PolicySnapshot,
    command: &str,
    windows: bool,
    fallback: impl Fn(&str) -> Decision,
) -> CheckResult {
    let segments = segments(command, windows);
    let mut decision = Decision::Allow;
    let mut matched_rules = Vec::new();
    for segment in &segments {
        let default = fallback(&segment.source);
        let evaluation = snapshot.evaluate(&segment.argv, default);
        // Dynamic commands can still be explicitly forbidden/prompted; never upgrade
        // their uncertain argv to allow. A wrapper's literal child is also inspected.
        let value = if !segment.literal && evaluation.decision == Decision::Allow {
            default
        } else {
            evaluation.decision
        };
        decision = decision.max(value);
        matched_rules.extend(evaluation.matched_rules);
    }
    CheckResult {
        decision,
        matched_rules,
        segments,
        diagnostics: snapshot.diagnostics.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(text: &str) -> (tempfile::TempDir, PolicyStore) {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("default.rules"), text).unwrap();
        let store = PolicyStore::new(root.path());
        (root, store)
    }
    #[test]
    fn strict_rules_examples_and_bad_file_isolation() {
        let (root, store) = fixture(
            "prefix_rule(pattern=['git',['status','diff']],match=['git status -sb'],not_match=['git push'])\nprefix_rule(pattern=['git','reset','--hard'],decision='forbidden',justification='keep work')",
        );
        fs::write(root.path().join("broken.rules"), "prefix_rule(!").unwrap();
        let snapshot = store.snapshot();
        assert_eq!(snapshot.diagnostics.len(), 1);
        assert_eq!(
            snapshot
                .evaluate(
                    &["git".into(), "status".into(), "-sb".into()],
                    Decision::Prompt
                )
                .decision,
            Decision::Allow
        );
        assert_eq!(
            check_shell(&snapshot, "git status; git reset --hard", false, |_| {
                Decision::Prompt
            })
            .decision,
            Decision::Forbidden
        );
        assert_eq!(
            check_shell(&snapshot, "echo 'git reset --hard'", false, |_| {
                Decision::Prompt
            })
            .decision,
            Decision::Prompt
        );
    }
    #[test]
    fn persistent_reload_revoke_and_common_prefixes() {
        let (_root, store) = fixture("");
        for prefix in [
            vec!["git", "status"],
            vec!["git", "diff"],
            vec!["cargo", "test"],
            vec!["cargo", "check"],
            vec!["npm", "test"],
            vec!["npm", "run"],
            vec!["pytest"],
        ] {
            store
                .save_prefix(&prefix.into_iter().map(String::from).collect::<Vec<_>>())
                .unwrap();
        }
        let restored = PolicyStore::new(store.path());
        let snapshot = restored.snapshot();
        assert_eq!(snapshot.rules.len(), 7);
        let status = snapshot
            .rules
            .iter()
            .find(|r| r.pattern == [vec!["git".to_owned()], vec!["status".to_owned()]])
            .unwrap();
        restored.set_enabled(&status.id, false).unwrap();
        assert_eq!(
            restored
                .snapshot()
                .evaluate(&["git".into(), "status".into()], Decision::Prompt)
                .decision,
            Decision::Prompt
        );
        restored.set_enabled(&status.id, true).unwrap();
        restored.remove(&status.id).unwrap();
        assert_eq!(restored.snapshot().rules.len(), 6);
        for bad in [
            vec!["rm"],
            vec!["bash", "-c"],
            vec!["powershell"],
            vec!["cmd", "/c"],
        ] {
            assert!(
                store
                    .save_prefix(&bad.into_iter().map(String::from).collect::<Vec<_>>())
                    .is_err()
            );
        }
    }
    #[test]
    fn host_identity_and_overlap() {
        let (_root, store) = fixture(
            "host_executable(name='git',paths=['/usr/bin/git'])\nprefix_rule(pattern=['git','status'])\nprefix_rule(pattern=['git'],decision='prompt')",
        );
        let s = store.snapshot();
        assert!(s.diagnostics.is_empty(), "{:?}", s.diagnostics);
        assert_eq!(
            s.evaluate(
                &["/usr/bin/git".into(), "status".into()],
                Decision::Forbidden
            )
            .decision,
            Decision::Prompt
        );
        assert_eq!(
            s.evaluate(&["/tmp/git".into(), "status".into()], Decision::Forbidden)
                .decision,
            Decision::Forbidden
        );
    }
    #[test]
    fn shell_wrappers_and_dynamic_commands_keep_stricter_decisions() {
        let (_root, store) = fixture(
            "prefix_rule(pattern=['git','reset','--hard'],decision='forbidden')\nprefix_rule(pattern=['echo'])\nprefix_rule(pattern=['git','status'])",
        );
        let snapshot = store.snapshot();
        for cmd in [
            "sh -c 'git reset --hard'",
            "git status && git reset --hard",
            "echo $(git reset --hard)",
        ] {
            assert_eq!(
                check_shell(&snapshot, cmd, false, |_| Decision::Allow).decision,
                Decision::Forbidden,
                "{cmd}"
            );
        }
        assert_eq!(
            check_shell(&snapshot, "echo '$HOME * ?'", false, |_| Decision::Prompt).decision,
            Decision::Allow
        );
        assert_eq!(
            check_shell(&snapshot, "git status $ARGS", false, |_| Decision::Prompt).decision,
            Decision::Prompt
        );
    }

    #[test]
    fn failed_write_is_not_authorization_and_revoked_prefix_can_be_reapproved() {
        let (root, store) = fixture("");
        let prefix = vec!["git".into(), "status".into()];
        store.save_prefix(&prefix).unwrap();
        let id = store.snapshot().rules[0].id.clone();
        store.remove(&id).unwrap();
        assert!(store.snapshot().rules.is_empty());
        store.save_prefix(&prefix).unwrap();
        assert_eq!(store.snapshot().rules.len(), 1);
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.path().join(".lock"))
            .unwrap();
        lock.try_lock().unwrap();
        let before = fs::read(root.path().join("default.rules")).unwrap();
        assert!(store.save_prefix(&["cargo".into(), "test".into()]).is_err());
        assert_eq!(before, fs::read(root.path().join("default.rules")).unwrap());
    }
    #[test]
    fn invalid_examples_isolate_file_and_empty_rule_directory_is_ordinary() {
        let (root, store) = fixture("prefix_rule(pattern=['git','status'],match=['git push'])");
        assert_eq!(store.snapshot().diagnostics.len(), 1);
        assert!(store.snapshot().rules.is_empty());
        fs::remove_file(root.path().join("default.rules")).unwrap();
        assert!(store.snapshot().diagnostics.is_empty());
    }
    #[test]
    fn concrete_interpreter_scripts_and_modules_are_not_blanket_disabled() {
        for command in [
            "python3 -m pytest -q",
            "python tools/check.py --verbose",
            "node tools/check.js",
            "bash scripts/build.sh",
        ] {
            assert!(suggested_prefix(command, false).is_some(), "{command}");
        }
        for command in [
            "python -c 'print(1)'",
            "node -e '1'",
            "bash -c 'echo hi'",
            "rm",
        ] {
            assert!(suggested_prefix(command, false).is_none(), "{command}");
        }
    }
}
