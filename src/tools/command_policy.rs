//! Pure command-risk classification. Ordinary is a policy fallback, not a safety proof.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandRisk {
    Ordinary,
    Dangerous(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandPlatform {
    Posix,
    PowerShell,
}

pub(super) fn assess(command: &str, platform: CommandPlatform) -> CommandRisk {
    scan(command, platform, false, 0)
}

fn scan(command: &str, platform: CommandPlatform, cmd: bool, depth: usize) -> CommandRisk {
    if depth > 8 {
        return CommandRisk::Dangerous("command wrapper nesting exceeds the analysis limit");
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
            // Method calls are syntax, unlike a quoted method name printed by echo.
            if platform == CommandPlatform::PowerShell
                && node.kind() == "invokation_expression"
                && has_url(source)
            {
                let mut members = node.walk();
                if node.named_children(&mut members).any(|child| {
                    child.kind() == "member_name"
                        && command[child.byte_range()]
                            .trim_matches(['\'', '"'])
                            .eq_ignore_ascii_case("shellexecute")
                }) {
                    return CommandRisk::Dangerous("external URL opened through ShellExecute");
                }
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
    }
    // Keep the original invocation on opaque/partially understood scripts. This is
    // a finite heuristic, not an allow rule or a proof about an arbitrary program.
    classify(&words(command, platform), platform, cmd, depth)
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
        return CommandRisk::Dangerous("command wrapper nesting exceeds the analysis limit");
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
        return CommandRisk::Dangerous("forced file removal");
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
            return CommandRisk::Dangerous("forced file removal");
        }
        if cmd
            && ((matches!(name.as_str(), "del" | "erase") && lower.iter().any(|arg| arg == "/f"))
                || (matches!(name.as_str(), "rd" | "rmdir")
                    && lower.iter().any(|arg| arg == "/s")
                    && lower.iter().any(|arg| arg == "/q")))
        {
            return CommandRisk::Dangerous("forced file removal");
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
            return CommandRisk::Dangerous("external URL opened by a host application");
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
    if name == "env" {
        let index = args.iter().position(|arg| {
            !arg.contains('=') && !matches!(arg.as_str(), "-i" | "--ignore-environment" | "--")
        });
        if let Some(index) = index {
            return classify(&args[index..], platform, cmd, depth + 1);
        }
    }
    if name == "sudo" {
        let mut index = 0;
        while let Some(arg) = args.get(index) {
            match arg.as_str() {
                "-u" | "-g" | "--user" | "--group" => index += 2,
                "-n" | "-E" | "-H" | "--" => index += 1,
                _ => return classify(&args[index..], platform, cmd, depth + 1),
            }
        }
    }
    CommandRisk::Ordinary
}

fn has_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("http://") || lower.contains("https://")
}

/// Preserve quoted arguments as single words. CST traversal, not this word reader,
/// locates executable commands nested in expressions, pipelines and control flow.
fn words(source: &str, platform: CommandPlatform) -> Vec<String> {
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
    fn wrapper_analysis_has_a_finite_depth() {
        let command = format!("{}rm -f target", "env ".repeat(100));
        assert!(matches!(
            assess(&command, CommandPlatform::Posix),
            CommandRisk::Dangerous(_)
        ));
    }
}
