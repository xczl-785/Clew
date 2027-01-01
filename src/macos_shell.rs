//! Host-owned non-interactive shell preparation; no sandbox policy or permissions.
use std::{io, path::Path};

pub(crate) struct PreparedCommand {
    pub argv: Vec<String>,
    pub cwd: String,
    pub environment: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct MacShell {
    environment: Vec<String>,
}

impl MacShell {
    pub fn new() -> io::Result<Self> {
        if !Path::new("/bin/sh").is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "system shell unavailable",
            ));
        }
        let mut environment = crate::child_environment::inherited();
        if !environment.iter().any(|entry| entry.starts_with("PATH=")) {
            environment.push("PATH=/usr/bin:/bin:/usr/sbin:/sbin".into());
        }
        Ok(Self { environment })
    }

    pub fn prepare(&self, script: &str, cwd: &Path) -> Result<PreparedCommand, &'static str> {
        Ok(PreparedCommand {
            argv: vec!["/bin/sh".into(), "-c".into(), script.to_owned()],
            cwd: cwd.to_str().ok_or("UnsupportedPathEncoding")?.to_owned(),
            environment: self.environment.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::child_environment_filter::allowed_environment_key as allowed_environment;

    #[test]
    fn script_is_a_single_argument_and_cwd_is_not_interpolated() {
        let shell = MacShell::new().unwrap();
        let script = "printf '%s' '空 格'; exit 7";
        let cwd = Path::new("/tmp/space ' $HOME");
        let prepared = shell.prepare(script, cwd).unwrap();
        assert_eq!(prepared.argv, ["/bin/sh", "-c", script]);
        assert_eq!(prepared.cwd, cwd.to_str().unwrap());
    }

    #[test]
    fn environment_blacklist_excludes_credentials_and_shell_startup_hooks() {
        let shell = MacShell {
            environment: vec!["PATH=/usr/bin:/bin".into()],
        };
        let prepared = shell.prepare("true", Path::new("/tmp")).unwrap();
        assert_eq!(prepared.environment, ["PATH=/usr/bin:/bin"]);
        assert!(!allowed_environment("OPENAI_API_KEY"));
        assert!(!allowed_environment("BASH_ENV"));
        assert!(!allowed_environment("SSH_AUTH_SOCK"));
        assert!(allowed_environment("HOME"));
        assert!(allowed_environment("PATH"));
    }
}
