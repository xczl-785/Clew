//! Windows shell compatibility only; no permissions, MXC policy, or result classification.
use base64::Engine;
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
        // Initialize UTF-8 before parsing user text, including parser diagnostics.
        // Save the final statement's status, then drain deferred object formatting
        // before exiting. Exiting inside Invoke-Expression loses buffered objects.
        // Default to failure if parsing prevents the status epilogue from running.
        // Two newlines separate trailing comments/continuations from the epilogue.
        let payload = base64::engine::general_purpose::STANDARD.encode(script);
        let script = format!(
            "try {{ [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 }} catch {{}}\n$__cbaCommandExitCode = 1\nInvoke-Expression ([System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{payload}')) + \"`n`n`$__cbaCommandExitCode = [int](-not `$?)\") | Out-Default\nexit $__cbaCommandExitCode"
        );
        Ok(PreparedCommand {
            argv: vec![
                executable,
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                script,
            ],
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

fn environment(windows: &Path) -> Vec<String> {
    // Explicit allowlist: never copy the application's full environment or credentials.
    let mut entries = vec![
        format!("SystemRoot={}", windows.display()),
        format!("windir={}", windows.display()),
    ];
    for key in [
        "SystemDrive",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "TEMP",
        "TMP",
        "PATH",
        "PATHEXT",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Ok(value) = std::env::var(key) {
            entries.push(format!("{key}={value}"));
        }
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
            ("cmd /d /c exit 7", 1),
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
        let encoded = prepared.argv[5]
            .split("FromBase64String('")
            .nth(1)
            .unwrap()
            .split('\'')
            .next()
            .unwrap();
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap(),
            script.as_bytes()
        );
    }
}
