use std::path::Path;

/// Executable identity only: arguments remain case-sensitive on every platform.
pub fn executable_lookup_key(raw: &str) -> String {
    executable_lookup_key_for_platform(raw, cfg!(windows))
}

/// Also used by the host's cross-platform shell analysis.
pub fn executable_lookup_key_for_platform(raw: &str, windows: bool) -> String {
    if !windows {
        return raw.to_owned();
    }
    let raw = raw.to_ascii_lowercase();
    for suffix in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(base) = raw.strip_suffix(suffix) {
            return base.to_owned();
        }
    }
    raw
}

pub(crate) fn executable_path_lookup_key(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(executable_lookup_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_identity_folds_once_and_posix_is_unchanged() {
        for suffix in ["EXE", "CMD", "BAT", "COM"] {
            assert_eq!(
                executable_lookup_key_for_platform(&format!("PYTHON.{suffix}"), true),
                "python"
            );
        }
        assert_eq!(
            executable_lookup_key_for_platform("cmd.exe.exe", true),
            "cmd.exe"
        );
        assert_eq!(
            executable_lookup_key_for_platform("CMD.EXE", false),
            "CMD.EXE"
        );
    }
}
