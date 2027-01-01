//! Pure command-risk classification. Ordinary is a policy fallback, not a safety proof.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandRisk {
    Ordinary,
    Dangerous(CommandRestriction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandRestriction {
    ForcedFileRemoval,
    ExternalUrlShellExecute,
    ExternalUrlHostApplication,
    WrapperNestingLimit,
}

impl CommandRestriction {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::ForcedFileRemoval => "forced_file_removal",
            Self::ExternalUrlShellExecute | Self::ExternalUrlHostApplication => {
                "external_url_launch"
            }
            Self::WrapperNestingLimit => "wrapper_nesting_limit",
        }
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::ForcedFileRemoval => "forced file removal",
            Self::ExternalUrlShellExecute => "external URL opened through ShellExecute",
            Self::ExternalUrlHostApplication => "external URL opened by a host application",
            Self::WrapperNestingLimit => "command wrapper nesting exceeds the analysis limit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandPlatform {
    Posix,
    PowerShell,
}

pub(crate) fn assess_cmd(command: &str) -> CommandRisk {
    scan(command, CommandPlatform::PowerShell, true, 0)
}

pub(crate) fn assess(command: &str, platform: CommandPlatform) -> CommandRisk {
    scan(command, platform, false, 0)
}

fn scan(command: &str, platform: CommandPlatform, cmd: bool, depth: usize) -> CommandRisk {
    if depth > 8 {
        return CommandRisk::Dangerous(CommandRestriction::WrapperNestingLimit);
    }
    let language = match (platform, cmd) {
        (CommandPlatform::PowerShell, false) => tree_sitter_powershell::LANGUAGE.into(),
        _ => tree_sitter_bash::LANGUAGE.into(),
    };
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&language)
        .expect("bundled command grammar must match tree-sitter");
    if let Some(tree) = parser.parse(command, None) {
        let mut pending = vec![tree.root_node()];
        while let Some(node) = pending.pop() {
            let source = &command[node.byte_range()];
            if node.kind() == "command" {
                let risk = classify(&words(source, platform), platform, cmd, depth);
                if risk != CommandRisk::Ordinary {
                    return risk;
                }
            }
            if let Some(restriction) = syntax_restriction(node, command, platform) {
                return CommandRisk::Dangerous(restriction);
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
    }
    // Keep the original invocation on opaque/partially understood scripts. This is
    // a finite heuristic, not an allow rule or a proof about an arbitrary program.
    classify(&words(command, platform), platform, cmd, depth)
}

/// Shared non-command syntax facts, consumed by both fallback and explicit rules.
pub(crate) fn syntax_restriction(
    node: tree_sitter::Node<'_>,
    command: &str,
    platform: CommandPlatform,
) -> Option<CommandRestriction> {
    if platform == CommandPlatform::PowerShell
        && node.kind() == "invokation_expression"
        && has_url(&command[node.byte_range()])
    {
        let mut members = node.walk();
        if node.named_children(&mut members).any(|child| {
            child.kind() == "member_name"
                && command[child.byte_range()]
                    .trim_matches(['\'', '"'])
                    .eq_ignore_ascii_case("shellexecute")
        }) {
            return Some(CommandRestriction::ExternalUrlShellExecute);
        }
    }
    None
}

fn executable(word: &str, platform: CommandPlatform) -> String {
    let word = match platform {
        CommandPlatform::Posix => word.rsplit('/').next().unwrap_or(word).to_owned(),
        CommandPlatform::PowerShell => word
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(word)
            .to_ascii_lowercase(),
    };
    if platform == CommandPlatform::PowerShell {
        for suffix in [".exe", ".cmd", ".bat", ".com"] {
            if let Some(base) = word.strip_suffix(suffix) {
                return base.to_owned();
            }
        }
    }
    word
}

fn classify(argv: &[String], platform: CommandPlatform, cmd: bool, depth: usize) -> CommandRisk {
    if depth > 8 {
        return CommandRisk::Dangerous(CommandRestriction::WrapperNestingLimit);
    }
    let argv = if platform == CommandPlatform::Posix {
        &argv[argv.iter().take_while(|word| word.contains('=')).count()..]
    } else {
        argv
    };
    let Some(first) = argv.first() else {
        return CommandRisk::Ordinary;
    };
    let name = executable(first, platform);
    let args = &argv[1..];
    if platform == CommandPlatform::Posix
        && name == "rm"
        && args
            .iter()
            .take_while(|arg| arg.as_str() != "--")
            .any(|arg| {
                arg == "--force"
                    || arg
                        .strip_prefix('-')
                        .is_some_and(|flags| !flags.starts_with('-') && flags.contains('f'))
            })
    {
        return CommandRisk::Dangerous(CommandRestriction::ForcedFileRemoval);
    }
    if platform == CommandPlatform::PowerShell {
        let lower: Vec<String> = args.iter().map(|arg| arg.to_ascii_lowercase()).collect();
        let forced = lower
            .iter()
            .any(|arg| arg == "-force" || arg.starts_with("-force:"));
        if matches!(
            name.as_str(),
            "remove-item" | "ri" | "rm" | "del" | "erase" | "rd" | "rmdir"
        ) && forced
        {
            return CommandRisk::Dangerous(CommandRestriction::ForcedFileRemoval);
        }
        if cmd
            && ((matches!(name.as_str(), "del" | "erase") && lower.iter().any(|arg| arg == "/f"))
                || (matches!(name.as_str(), "rd" | "rmdir")
                    && lower.iter().any(|arg| arg == "/s")
                    && lower.iter().any(|arg| arg == "/q")))
        {
            return CommandRisk::Dangerous(CommandRestriction::ForcedFileRemoval);
        }
        let url = args.iter().any(|arg| has_url(arg));
        if url
            && (matches!(
                name.as_str(),
                "start-process"
                    | "start"
                    | "saps"
                    | "invoke-item"
                    | "ii"
                    | "explorer"
                    | "mshta"
                    | "chrome"
                    | "msedge"
                    | "firefox"
                    | "brave"
                    | "opera"
                    | "vivaldi"
                    | "iexplore"
            ) || name == "rundll32"
                && lower
                    .iter()
                    .any(|arg| arg.contains("url.dll,fileprotocolhandler")))
        {
            return CommandRisk::Dangerous(CommandRestriction::ExternalUrlHostApplication);
        }
        if name == "cmd" {
            if let Some(index) = args
                .iter()
                .position(|arg| matches!(arg.to_ascii_lowercase().as_str(), "/c" | "/r" | "-c"))
            {
                return scan(&args[index + 1..].join(" "), platform, true, depth + 1);
            }
        }
        if matches!(name.as_str(), "powershell" | "pwsh") {
            if let Some(index) = args
                .iter()
                .position(|arg| matches!(arg.to_ascii_lowercase().as_str(), "-command" | "-c"))
            {
                // Unlike sh -c's single script operand, PowerShell -Command
                // consumes the remaining arguments as command text.
                return scan(&args[index + 1..].join(" "), platform, false, depth + 1);
            }
        }
    }
    if matches!(name.as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh") {
        if let Some(index) = args
            .iter()
            .position(|arg| matches!(arg.as_str(), "-c" | "-lc" | "-cl"))
        {
            if let Some(script) = args.get(index + 1) {
                return scan(script, CommandPlatform::Posix, false, depth + 1);
            }
        }
    }
    if name == "trap" {
        let action = args
            .first()
            .filter(|arg| arg.as_str() != "--")
            .or_else(|| args.get(1));
        if let Some(action) = action.filter(|arg| !arg.starts_with('-')) {
            return scan(action, platform, cmd, depth + 1);
        }
    }
    if matches!(name.as_str(), "env" | "sudo") {
        if let Some(child) = wrapper_command(&name, args) {
            return classify(&child, platform, cmd, depth + 1);
        }
    }
    CommandRisk::Ordinary
}

/// Peel only recognized wrapper flags. Shared by explicit rules and fallback.
/// env -S splits its operand into argv, rather than dropping executable text.
pub(crate) fn wrapper_command(name: &str, args: &[String]) -> Option<Vec<String>> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if arg == "--" {
            return Some(args[index + 1..].to_vec());
        }
        if name == "env"
            && (arg == "-S"
                || arg == "--split-string"
                || arg.starts_with("--split-string=")
                || (arg.starts_with("-S") && arg.len() > 2))
        {
            let (text, consumed) = if let Some(text) = arg
                .strip_prefix("--split-string=")
                .or_else(|| arg.strip_prefix("-S").filter(|s| !s.is_empty()))
            {
                (text, 1)
            } else {
                (args.get(index + 1)?.as_str(), 2)
            };
            let mut split = words(text, CommandPlatform::Posix);
            split.extend_from_slice(&args[index + consumed..]);
            return wrapper_command("env", &split);
        }
        let operand = match name {
            "env" => ["-u", "-g", "--unset", "-C", "--chdir"].contains(&arg.as_str()),
            "sudo" => [
                "-u",
                "-g",
                "--user",
                "--group",
                "-h",
                "--host",
                "-p",
                "--prompt",
                "-C",
                "--close-from",
                "-T",
                "--command-timeout",
                "-R",
                "--chroot",
                "-D",
                "--chdir",
                "-r",
                "--role",
                "-t",
                "--type",
            ]
            .contains(&arg.as_str()),
            _ => return None,
        };
        if operand {
            args.get(index + 1)?;
            index += 2;
            continue;
        }
        let flags: &[&str] = if name == "env" {
            &[
                "-i",
                "--ignore-environment",
                "-0",
                "--null",
                "-v",
                "--debug",
            ]
        } else {
            &[
                "-k",
                "-K",
                "-v",
                "-A",
                "-n",
                "-E",
                "-H",
                "-S",
                "-b",
                "-i",
                "-s",
                "--reset-timestamp",
                "--remove-timestamp",
                "--validate",
                "--askpass",
                "--non-interactive",
                "--preserve-env",
                "--set-home",
                "--stdin",
                "--background",
                "--login",
                "--shell",
            ]
        };
        let long_value = if name == "env" {
            &["--unset=", "--chdir="][..]
        } else {
            &[
                "--user=",
                "--group=",
                "--host=",
                "--prompt=",
                "--close-from=",
                "--command-timeout=",
                "--chroot=",
                "--chdir=",
                "--role=",
                "--type=",
                "--preserve-env=",
            ][..]
        };
        let short_value = if name == "env" {
            &["-u", "-g", "-C"][..]
        } else {
            &["-u", "-g", "-h", "-p", "-C", "-T", "-R", "-D", "-r", "-t"][..]
        };
        let short_flag_bundle = name == "sudo"
            && arg.starts_with('-')
            && !arg.starts_with("--")
            && arg.len() > 2
            && arg[1..].chars().all(|flag| {
                matches!(
                    flag,
                    'k' | 'K' | 'v' | 'A' | 'n' | 'E' | 'H' | 'S' | 'b' | 'i' | 's'
                )
            });
        if short_flag_bundle
            || flags.contains(&arg.as_str())
            || long_value.iter().any(|p| arg.starts_with(p))
            || short_value
                .iter()
                .any(|p| arg.starts_with(p) && arg.len() > p.len())
        {
            index += 1;
            continue;
        }
        if arg.starts_with('-') {
            return None;
        }
        if arg.split_once('=').is_some_and(|(key, _)| {
            !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }) {
            index += 1;
            continue;
        }
        return Some(args[index..].to_vec());
    }
    None
}

fn has_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("http://") || lower.contains("https://")
}

/// Preserve quoted arguments as single words. CST traversal, not this word reader,
/// locates executable commands nested in expressions, pipelines and control flow.
pub(crate) fn words(source: &str, platform: CommandPlatform) -> Vec<String> {
    let mut chars = source.chars().peekable();
    let mut result = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote = None;
    while let Some(ch) = chars.next() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                if delimiter == '\''
                    && platform == CommandPlatform::PowerShell
                    && chars.peek() == Some(&'\'')
                {
                    chars.next();
                    word.push('\'');
                } else {
                    quote = None;
                }
            } else if delimiter == '"'
                && ch
                    == if platform == CommandPlatform::Posix {
                        '\\'
                    } else {
                        '`'
                    }
            {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            } else {
                word.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                started = true;
                quote = Some(ch);
            }
            '\\' if platform == CommandPlatform::Posix => {
                started = true;
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            '`' if platform == CommandPlatform::PowerShell => {
                started = true;
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            ';' | '|' | '>' | '<' => break,
            '&' if word.is_empty()
                && result.is_empty()
                && platform == CommandPlatform::PowerShell => {}
            '&' => break,
            '(' | ')' | '{' | '}' => {
                if started {
                    result.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ if ch.is_whitespace() => {
                if started {
                    result.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                started = true;
                word.push(ch);
            }
        }
    }
    if started {
        result.push(word);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_options_do_not_hide_the_executable() {
        for command in [
            "env -u TOKEN rm -rf fixture",
            "env --unset=TOKEN rm -rf fixture",
            "env -C /tmp rm -rf fixture",
            "env -g GROUP rm -rf fixture",
            "env -S 'rm -rf' fixture",
            "env --split-string='rm -rf' fixture",
            "sudo -k rm -rf fixture",
            "sudo -kn rm -rf fixture",
            "sudo -kA rm -rf fixture",
            "sudo -v -A -u nobody rm -rf fixture",
        ] {
            assert!(
                matches!(
                    assess(command, CommandPlatform::Posix),
                    CommandRisk::Dangerous(_)
                ),
                "{command}"
            );
        }
        for command in [
            "env -u rm echo harmless",
            "env -C /tmp echo harmless",
            "sudo -k echo harmless",
            "sudo -kn echo harmless",
            "sudo -kA echo harmless",
        ] {
            assert_eq!(
                assess(command, CommandPlatform::Posix),
                CommandRisk::Ordinary,
                "{command}"
            );
        }
    }

    #[test]
    fn wrapper_unknown_or_operand_short_options_are_not_skipped_as_flags() {
        assert!(wrapper_command("sudo", &["-kZ".into(), "echo".into()]).is_none());
        assert!(wrapper_command("sudo", &["-ku".into(), "nobody".into(), "echo".into()]).is_none());
        assert_eq!(
            wrapper_command(
                "sudo",
                &["-kn".into(), "-u".into(), "rm".into(), "echo".into()]
            ),
            Some(vec!["echo".into()])
        );
    }

    #[test]
    fn posix_forced_removal_is_found_in_commands_not_printed_text() {
        for command in [
            "rm -rf /tmp/example",
            "rm --force -- /tmp/example",
            "rm -fr '/tmp/a b'",
            "pwd; rm -f target",
            "cat input | rm -f target",
            "true && rm -f target",
            "if test -f target; then rm -f target; fi",
            "echo $(rm -f target)",
            "sudo env MODE=test /bin/rm -rf target",
            "sudo -u root -- /bin/rm -f target",
            "MODE=test rm -f target",
            "bash -c 'rm -rf target'",
            "trap 'rm -f target' EXIT",
            "trap -- 'rm -f target' EXIT",
            "rm -f \"$target\"",
        ] {
            assert!(
                matches!(
                    assess(command, CommandPlatform::Posix),
                    CommandRisk::Dangerous(_)
                ),
                "{command}"
            );
        }
        for command in [
            "pwd",
            "cargo test",
            "unknown-program --write target",
            "rm -r target",
            "rm -- -force",
            "echo 'rm -rf target'",
            "printf '%s' 'rm -rf target'",
            "cat 'rm -rf target'",
            "echo \"$variable\"",
            "program > output",
            "python -c 'print(\"rm -rf target\")'",
            "bash -c '' 'rm -rf target'",
        ] {
            assert_eq!(
                assess(command, CommandPlatform::Posix),
                CommandRisk::Ordinary,
                "{command}"
            );
        }
    }

    #[test]
    fn powershell_forced_deletion_and_external_url_open_are_recognized() {
        for command in [
            "Remove-Item -LiteralPath target -Force",
            "ri target -Recurse -Force",
            "rm target -Force",
            "Write-Output ok; Remove-Item $target -Force",
            "if ($true) { Remove-Item target -Force }",
            "Get-Content input | Remove-Item target -Force",
            "& 'C:\\Windows\\System32\\cmd.exe' /c 'del /f target'",
            "cmd.exe /c 'rmdir /s /q target'",
            "cmd.exe /c 'echo ok&del /f target'",
            "pwsh -Command 'Remove-Item target -Force'",
            "pwsh -Command Remove-Item target -Force",
            "powershell -NoProfile -Command Remove-Item target -Force",
            "Start-Process 'https://example.com'",
            "saps https://example.com",
            "Invoke-Item 'https://example.com'",
            "msedge.exe https://example.com",
            "rundll32.exe url.dll,FileProtocolHandler https://example.com",
            "$browser.ShellExecute('https://example.com')",
        ] {
            assert!(
                matches!(
                    assess(command, CommandPlatform::PowerShell),
                    CommandRisk::Dangerous(_)
                ),
                "{command}"
            );
        }
        for command in [
            "Get-Location",
            "Remove-Item target",
            "rm -filter '*.tmp' target",
            "rm -f target",
            "Get-ChildItem -Force; Remove-Item target",
            "Write-Output 'Remove-Item target -Force'",
            "Write-Output 'Start-Process https://example.com'",
            "Write-Output '$browser.ShellExecute(https://example.com)'",
            "[Console]::WriteLine('ShellExecute https://example.com')",
            "$writer.WriteLine('ShellExecute https://example.com')",
            "Start-Process notepad.exe",
            "explorer.exe C:\\work",
            "unknown-program $value",
            "cmd.exe /c 'echo del /f target'",
        ] {
            assert_eq!(
                assess(command, CommandPlatform::PowerShell),
                CommandRisk::Ordinary,
                "{command}"
            );
        }
    }

    #[test]
    fn policy_feedback_distinguishes_both_shells_external_urls_and_wrapper_limits() {
        use crate::approvals::{
            ApprovalError, ApprovalMode, ApprovalSource, Receipt, RejectedApproval,
        };
        let nested = format!("{}rm -f target", "env ".repeat(100));
        for (command, platform, expected) in [
            (
                "rm -f -- target",
                CommandPlatform::Posix,
                "forced_file_removal",
            ),
            (
                "Remove-Item -LiteralPath target -Force",
                CommandPlatform::PowerShell,
                "forced_file_removal",
            ),
            (
                "Start-Process 'https://example.invalid'",
                CommandPlatform::PowerShell,
                "external_url_launch",
            ),
            (
                nested.as_str(),
                CommandPlatform::Posix,
                "wrapper_nesting_limit",
            ),
        ] {
            let CommandRisk::Dangerous(restriction) = assess(command, platform) else {
                panic!("fixture did not reach the existing restriction");
            };
            let mut receipt =
                Receipt::from_error(ApprovalMode::FullAccess, 1, ApprovalError::Forbidden)
                    .with_rationale("fixture-display-only");
            receipt.source = ApprovalSource::PolicyDeny;
            let rejection = RejectedApproval {
                receipt,
                command_restriction: Some(restriction),
                requires_human: false,
            };
            let failure = super::super::approval_failure_for_model(
                ApprovalError::Forbidden,
                Some(&rejection),
            );
            let result: serde_json::Value = serde_json::from_str(failure.content()).unwrap();
            assert_eq!(result["error"]["policy_reason"], expected);
            assert_eq!(result["started"], false);
            assert!(!failure.content().contains("example.invalid"));
            assert!(!failure.content().contains("fixture-display-only"));
        }
    }

    #[test]
    fn wrapper_analysis_has_a_finite_depth() {
        let command = format!("{}rm -f target", "env ".repeat(100));
        assert!(matches!(
            assess(&command, CommandPlatform::Posix),
            CommandRisk::Dangerous(_)
        ));
    }
}
