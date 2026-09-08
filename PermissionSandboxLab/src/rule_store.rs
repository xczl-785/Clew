use crate::model::*;

/// Storage is separate from simulated command filesystem operations.
pub trait RuleStore {
    fn load(&self) -> Result<Vec<OperationRule>, String>;
    fn save(&mut self, rules: &[OperationRule]) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemoryRuleStore(pub Vec<OperationRule>);

impl RuleStore for MemoryRuleStore {
    fn load(&self) -> Result<Vec<OperationRule>, String> {
        Ok(self.0.clone())
    }
    fn save(&mut self, rules: &[OperationRule]) -> Result<(), String> {
        self.0 = rules.to_vec();
        Ok(())
    }
}

/// This file is a lab format, never a Codex .rules configuration file.
pub struct FileRuleStore(pub std::path::PathBuf);

impl RuleStore for FileRuleStore {
    fn load(&self) -> Result<Vec<OperationRule>, String> {
        match std::fs::read_to_string(&self.0) {
            Ok(text) => decode(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(format!("read rule store: {e}")),
        }
    }

    fn save(&mut self, rules: &[OperationRule]) -> Result<(), String> {
        use std::io::Write;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let text = encode(rules)?;
        if let Some(parent) = self.0.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| format!("create rule directory: {e}"))?;
        }
        let temporary = self.0.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| format!("create temporary rule file: {e}"))?;
        let written = file
            .write_all(text.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| std::fs::rename(&temporary, &self.0));
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|e| format!("save rule store: {e}"))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("invalid hex field".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "invalid hex field".into()))
        .collect()
}

fn string(text: &str) -> Result<String, String> {
    String::from_utf8(unhex(text)?).map_err(|_| "non-UTF8 path or host".into())
}

fn encode(rules: &[OperationRule]) -> Result<String, String> {
    let mut output = String::from("permission-lab-rules-v1\n");
    for rule in rules {
        if !rule.valid() {
            return Err("invalid operation rule".into());
        }
        let (kind, fields) = match &rule.operation {
            Operation::Read(path) => ("read", vec![hex(path.as_bytes())]),
            Operation::Network(host) => ("network", vec![hex(host.as_bytes())]),
            Operation::Write(path, bytes) => ("write", vec![hex(path.as_bytes()), hex(bytes)]),
            Operation::Append(path, bytes) => ("append", vec![hex(path.as_bytes()), hex(bytes)]),
            Operation::Copy { from, to } => {
                ("copy", vec![hex(from.as_bytes()), hex(to.as_bytes())])
            }
        };
        let decision = match rule.decision {
            PolicyDecision::Allow => "allow",
            PolicyDecision::Prompt => "prompt",
            PolicyDecision::Forbidden => "forbidden",
        };
        output.push_str(&format!(
            "{decision}\t{}\t{kind}\t{}\n",
            hex(rule.cwd.as_bytes()),
            fields.join("\t")
        ));
    }
    Ok(output)
}

fn decode(text: &str) -> Result<Vec<OperationRule>, String> {
    let mut lines = text.lines();
    if lines.next() != Some("permission-lab-rules-v1") {
        return Err("invalid rule store header".into());
    }
    let mut rules = Vec::new();
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        let [decision, cwd, kind, rest @ ..] = fields.as_slice() else {
            return Err("invalid rule record".into());
        };
        let decision = match *decision {
            "allow" => PolicyDecision::Allow,
            "prompt" => PolicyDecision::Prompt,
            "forbidden" => PolicyDecision::Forbidden,
            _ => return Err("invalid rule decision".into()),
        };
        let operation = match (*kind, rest) {
            ("read", [path]) => Operation::Read(string(path)?),
            ("network", [host]) => Operation::Network(string(host)?),
            ("write", [path, data]) => Operation::Write(string(path)?, unhex(data)?),
            ("append", [path, data]) => Operation::Append(string(path)?, unhex(data)?),
            ("copy", [from, to]) => Operation::Copy {
                from: string(from)?,
                to: string(to)?,
            },
            _ => return Err("invalid rule operation or field count".into()),
        };
        let rule = OperationRule {
            cwd: string(cwd)?,
            operation,
            decision,
        };
        if !rule.valid() {
            return Err("invalid rule paths".into());
        }
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    Ok(rules)
}
