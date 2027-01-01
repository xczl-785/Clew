//! Windows shell compatibility only; no permissions, MXC policy, or result classification.
use std::{
    io,
    path::{Path, PathBuf},
};

pub(crate) struct PreparedCommand {
    pub argv: Vec<String>,
    pub cwd: String,
    pub environment: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct WindowsPowerShell {
    executable: PathBuf,
    environment: Vec<String>,
}

impl WindowsPowerShell {
    pub fn new() -> io::Result<Self> {
        let windows = windows_directory()?;
        let executable = windows.join("System32/WindowsPowerShell/v1.0/powershell.exe");
        if !executable.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Windows PowerShell unavailable",
            ));
        }
        Ok(Self {
            executable,
            environment: environment(&windows),
        })
    }

    /// The caller has already resolved and authorized cwd. Simplification changes
    /// only shell representation, never the paths used for permission checks.
    pub fn prepare(&self, script: &str, cwd: &Path) -> Result<PreparedCommand, &'static str> {
        let cwd = dunce::simplified(cwd)
            .to_str()
            .ok_or("UnsupportedPathEncoding")?
            .to_owned();
        let executable = self
            .executable
            .to_str()
            .ok_or("UnsupportedPathEncoding")?
            .to_owned();
        // A literal (not encoded) script string keeps Unicode initialization
        // ahead of user parsing, including parser diagnostics. Single-quote
        // doubling is PowerShell quoting, never interpolation or obfuscation.
        let literal = quote_script_literal(&format!(
            "{script}\n\n$script:__clewSucceeded=$?\n$script:__clewNativeExitCode=$LASTEXITCODE"
        ));
        let script = format!(
            "[Console]::InputEncoding=[System.Text.UTF8Encoding]::new($false)\n[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)\n$OutputEncoding=[System.Text.UTF8Encoding]::new($false)\n$global:LASTEXITCODE=0\n$script:__clewSucceeded=$false\n$script:__clewNativeExitCode=0\ntry {{ & ([ScriptBlock]::Create('{literal}')) | Out-Default }} catch {{ Write-Error $_ }}\nif ($script:__clewSucceeded) {{ exit 0 }}\nif ($script:__clewNativeExitCode -ne 0) {{ exit $script:__clewNativeExitCode }}\nexit 1"
        );
        let argv = vec![
            executable,
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            script,
        ];
        if windows_command_line_units(&argv) > 32_767 {
            return Err("CommandTooLarge");
        }
        Ok(PreparedCommand {
            argv,
            cwd,
            environment: self.environment.clone(),
        })
    }
}

pub(crate) fn windows_directory() -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buffer = vec![0u16; 32768];
    // The OS supplies the interpreter root; never search repository cwd or PATH.
    let length = unsafe {
        windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW(
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    if length == 0 || length as usize >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
}

fn quote_script_literal(script: &str) -> String {
    let mut quoted = String::with_capacity(script.len());
    for character in script.chars() {
        // PowerShell's single-quote token class includes all four smart quotes.
        // Doubled quote characters produce the original character, not ASCII.
        if matches!(
            character,
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}'
        ) {
            quoted.push(character);
        }
        quoted.push(character);
    }
    quoted
}

// Mirrors the CRT escaping used by the native launcher, including quotes,
// doubled trailing backslashes, argument separators and the final NUL.
fn windows_command_line_units(argv: &[String]) -> usize {
    let mut units = 1 + argv.len().saturating_sub(1);
    for argument in argv {
        units += 2;
        let mut slashes = 0;
        for character in argument.chars() {
            if character == '\\' {
                slashes += 1;
                continue;
            }
            units += if character == '"' {
                slashes * 2 + 1
            } else {
                slashes
            };
            slashes = 0;
            units += character.len_utf16();
        }
        units += slashes * 2;
    }
    units
}

fn environment(windows: &Path) -> Vec<String> {
    let mut entries = crate::child_environment::inherited();
    crate::child_environment::set(&mut entries, "SystemRoot", &windows.display().to_string());
    crate::child_environment::set(&mut entries, "windir", &windows.display().to_string());
    // Explicit host-computed proxies replace inherited variants, not vice versa.
    for (key, value) in crate::network_policy::stdio_system_proxy_env() {
        crate::child_environment::set(&mut entries, &key, &value);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn execute(script: &str) -> std::process::Output {
        let prepared = WindowsPowerShell::new()
            .unwrap()
            .prepare(script, &std::env::current_dir().unwrap())
            .unwrap();
        let mut command = std::process::Command::new(&prepared.argv[0]);
        command
            .args(&prepared.argv[1..])
            .current_dir(&prepared.cwd)
            .env_clear();
        for entry in prepared.environment {
            let (key, value) = entry.split_once('=').unwrap();
            command.env(key, value);
        }
        command.output().unwrap()
    }

    #[test]
    fn execution_flushes_formatted_objects_and_preserves_unicode() {
        let output =
            execute("Get-Location; [pscustomobject]@{Probe='OBJECT_OK'}; Write-Output '中文输出'");
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("OBJECT_OK"), "{stdout:?}");
        assert!(stdout.contains("中文输出"), "{stdout:?}");
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        let output = execute("Get-Location");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let cwd = std::env::current_dir().unwrap();
        assert!(
            stdout.contains(dunce::simplified(&cwd).to_str().unwrap()),
            "{stdout:?}"
        );
    }

    #[test]
    fn execution_preserves_powershell_exit_status() {
        for (script, expected) in [
            ("Write-Output 'ok'", 0),
            ("Write-Error 'EXPECTED'", 1),
            ("throw '中文错误'", 1),
            ("if ('中文解析错误'", 1),
            ("cmd /d /c exit 7", 7),
            ("exit 7", 7),
            ("Write-Error 'EXPECTED'; Write-Output 'after'", 0),
        ] {
            let output = execute(script);
            assert_eq!(output.status.code(), Some(expected), "{script}");
            String::from_utf8(output.stdout).unwrap();
            String::from_utf8(output.stderr).unwrap();
        }
    }

    #[test]
    fn preparation_preserves_paths_that_require_verbatim_semantics() {
        let shell = WindowsPowerShell::new().unwrap();
        let long = format!(r"\\?\D:\{}", "directory\\".repeat(35));
        for path in [
            r"\\?\UNC\server\share\work",
            r"\\?\D:\name.",
            r"\\?\D:\CON",
            &long,
        ] {
            let prepared = shell.prepare("exit 0", Path::new(path)).unwrap();
            assert_eq!(prepared.cwd, path);
        }
    }

    #[test]
    fn preparation_keeps_script_literal_and_noninteractive_flags() {
        let shell = WindowsPowerShell::new().unwrap();
        let script = "Write-Output '中文';\n# quotes \" and trailing backtick `";
        let prepared = shell
            .prepare(script, Path::new(r"\\?\D:\space 中文 ' dir"))
            .unwrap();
        assert_eq!(prepared.cwd, r"D:\space 中文 ' dir");
        assert_eq!(
            &prepared.argv[1..5],
            ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]
        );
        assert!(prepared.argv[5].contains(&quote_script_literal(script)));
        assert!(!prepared.argv[5].contains("Invoke-Expression"));
        assert!(!prepared.argv[5].contains("FromBase64String"));
    }

    #[test]
    fn long_scripts_avoid_base64_expansion_and_final_argv_is_bounded() {
        let shell = WindowsPowerShell::new().unwrap();
        let cwd = std::env::current_dir().unwrap();
        let script = format!("# {}\nWrite-Output 'long'", "x".repeat(25_000));
        let prepared = shell.prepare(&script, &cwd).unwrap();
        assert!(windows_command_line_units(&prepared.argv) < 32_767);
        assert!(matches!(
            shell.prepare(&"x".repeat(32_767), &cwd),
            Err("CommandTooLarge")
        ));
        assert!(matches!(
            shell.prepare(&"\"".repeat(17_000), &cwd),
            Err("CommandTooLarge")
        ));
        assert_eq!(windows_command_line_units(&["a".into(), "\"\\".into()]), 11);
    }

    #[test]
    fn smart_quote_text_and_trailing_comments_remain_literal() {
        let output = execute("Write-Output \"中文 ‘one’ ‚two‛\"; # ‘smart’ trailing `");
        assert!(output.status.success(), "{:?}", output.stderr);
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "中文 ‘one’ ‚two‛"
        );
    }

    #[test]
    fn utf8_pipeline_to_native_child_roundtrips_chinese() {
        // A second system PowerShell consumes raw stdin as a native process.
        // This covers PS5.1's otherwise-ASCII $OutputEncoding pipe boundary.
        let output = execute(
            "'中文管道' | & $PSHOME\\powershell.exe -NoProfile -NonInteractive -Command \"[Console]::InputEncoding=[System.Text.UTF8Encoding]::new(`$false); [Console]::OutputEncoding=[System.Text.UTF8Encoding]::new(`$false); [Console]::Write([Console]::In.ReadToEnd())\"",
        );
        assert!(output.status.success());
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("中文管道")
        );
    }
}
