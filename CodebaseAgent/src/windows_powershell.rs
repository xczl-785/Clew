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
        // Own argv construction instead of parsing flags: -NonInteractive must
        // not accidentally disable initialization. Keep user text as one argument.
        let script = format!(
            "try {{ [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 }} catch {{}}\n{script}"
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

fn windows_directory() -> io::Result<PathBuf> {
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
        let (_, original) = prepared.argv[5].split_once('\n').unwrap();
        assert_eq!(original, script);
    }
}
