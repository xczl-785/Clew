//! Bounded helper diagnostics. Never authority for the MXC1 state machine.
//! Only fixed classifications and explicit numeric Win32 codes leave the helper;
//! raw logger text can contain paths, command arguments and credentials.
use crate::request::RequestError;
use std::io::{self, Write};

pub const MAX_DIAGNOSTIC_BYTES: usize = 1024;

pub fn win32_code(detail: &str) -> Option<u32> {
    for prefix in ["WIN32_ERROR(", "os error "] {
        if let Some((_, suffix)) = detail.split_once(prefix) {
            let digits: String = suffix
                .chars()
                .take_while(char::is_ascii_digit)
                .take(10)
                .collect();
            if let Ok(code) = digits.parse() {
                return Some(code);
            }
        }
    }
    None
}

pub fn write_diagnostic(
    mut writer: impl Write,
    stage: &'static str,
    request_error: Option<RequestError>,
    win32: Option<u32>,
    logger: &str,
) -> io::Result<()> {
    // Classify at most the last 4 KiB; do not transmit untrusted fragments, even
    // when they look innocuous. A fixed vocabulary keeps secrets out of logs.
    let tail: String = logger
        .chars()
        .rev()
        .take(4096)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let summary: Vec<_> = [
        "CreateProcessW",
        "CreateProcessSecurityEnvironment",
        "Experimental_CreateProcessInSandbox",
        "GetProcAddress",
        "LoadLibrary",
        "filesystem",
        "network",
        "denied",
        "unsupported",
        "failed",
    ]
    .into_iter()
    .filter(|word| {
        tail.to_ascii_lowercase()
            .contains(&word.to_ascii_lowercase())
    })
    .take(6)
    .collect();
    let value = serde_json::json!({"source":"mxc-helper", "stage":stage,
        "request_error":request_error.map(|error| format!("{error:?}")), "win32":win32,
        "logger_summary":summary, "logger_bytes":logger.len(), "logger_truncated":logger.len()>4096});
    let encoded = format!("{value}\n");
    if encoded.len() > MAX_DIAGNOSTIC_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "diagnostic exceeds bound",
        ));
    }
    writer.write_all(encoded.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostics_keep_codes_but_never_raw_secrets_or_paths() {
        let log = format!(
            "{} CreateProcessW failed C:\\private\\key API_KEY=super-secret WIN32_ERROR(5)",
            "private".repeat(1000)
        );
        let mut bytes = Vec::new();
        write_diagnostic(
            &mut bytes,
            "spawn",
            Some(RequestError::CommandLine),
            win32_code(&log),
            &log,
        )
        .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.len() <= MAX_DIAGNOSTIC_BYTES);
        assert!(
            text.contains("CommandLine")
                && text.contains("CreateProcessW")
                && text.contains("\"win32\":5")
        );
        for secret in ["super-secret", "C:\\", "private", "API_KEY"] {
            assert!(!text.contains(secret));
        }
        assert!(text.contains("\"logger_truncated\":true"));
    }
    #[test]
    fn unrelated_numbers_are_not_claimed_as_os_errors() {
        assert_eq!(win32_code("exit 7 path123"), None);
        assert_eq!(win32_code("(os error 53)"), Some(53));
    }
}
