//! libsecret's supported command-line client. Secrets travel only through pipes,
//! never argv or diagnostics; Auto mode falls back to ProtectedStore's 0600 files.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{ffi::OsStr, process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LIMIT: usize = 2 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);
const UNAVAILABLE: &str = "Secret Service unavailable";
struct Secret(Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}
struct Output {
    success: bool,
    absent: bool,
    bytes: Secret,
}

fn run(
    program: &OsStr,
    args: &[&str],
    input: Option<Vec<u8>>,
    deadline: Duration,
) -> Result<Option<Output>, String> {
    // The store is synchronous and may be called from a Tokio worker. A small
    // dedicated runtime makes the OS process timeout independent of that worker.
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| UNAVAILABLE.to_owned())?;
                runtime.block_on(async {
                    let input = input.map(Secret);
                    let mut command = tokio::process::Command::new(program);
                    command
                        .args(args)
                        .kill_on_drop(true)
                        .stdin(if input.is_some() {
                            Stdio::piped()
                        } else {
                            Stdio::null()
                        })
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped());
                    let mut child = match command.spawn() {
                        Ok(child) => child,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                        Err(_) => return Err(UNAVAILABLE.to_owned()),
                    };
                    let result = tokio::time::timeout(deadline, async {
                        let stdin = child.stdin.take();
                        let mut stdout = child
                            .stdout
                            .take()
                            .ok_or(UNAVAILABLE)?
                            .take((LIMIT + 1) as u64);
                        let mut stderr = child.stderr.take().ok_or(UNAVAILABLE)?.take(8193);
                        let mut output = Secret(Vec::new());
                        let mut diagnostic = Secret(Vec::new());
                        let write = async {
                            if let (Some(mut stdin), Some(input)) = (stdin, input.as_ref()) {
                                stdin.write_all(&input.0).await?;
                                stdin.shutdown().await?;
                            }
                            Ok::<_, std::io::Error>(())
                        };
                        let (sent, read, errors) = tokio::join!(
                            write,
                            stdout.read_to_end(&mut output.0),
                            stderr.read_to_end(&mut diagnostic.0),
                        );
                        if sent.is_err()
                            || read.is_err()
                            || errors.is_err()
                            || output.0.len() > LIMIT
                            || diagnostic.0.len() > 8192
                        {
                            return Err(UNAVAILABLE.to_owned());
                        }
                        let status = child.wait().await.map_err(|_| UNAVAILABLE.to_owned())?;
                        Ok(Some(Output {
                            success: status.success(),
                            absent: status.code() == Some(1) && diagnostic.0.is_empty(),
                            bytes: output,
                        }))
                    })
                    .await;
                    match result {
                        Ok(Ok(output)) => Ok(output),
                        other => {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            match other {
                                Ok(Err(error)) => Err(error),
                                Err(_) => Err("Secret Service timed out".to_owned()),
                                _ => unreachable!(),
                            }
                        }
                    }
                })
            })
            .join()
            .map_err(|_| UNAVAILABLE.to_owned())?
    })
}
fn attributes<'a>(operation: &'a str, namespace: &'a str, key: &'a str) -> Vec<&'a str> {
    let mut args = vec![operation];
    if operation == "store" {
        args.push("--label=Clew credential");
    }
    args.extend(["application", "clew", "namespace", namespace, "key", key]);
    args
}
pub fn read(namespace: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
    read_with(OsStr::new("secret-tool"), namespace, key)
}
fn read_with(program: &OsStr, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
    let Some(mut output) = run(
        program,
        &attributes("lookup", namespace, key),
        None,
        DEADLINE,
    )?
    else {
        return Err(UNAVAILABLE.into());
    };
    if output.absent {
        return Ok(None);
    }
    if !output.success {
        return Err(UNAVAILABLE.into());
    }
    // secret-tool appends a line terminator to the textual secret.
    while output
        .bytes
        .0
        .last()
        .is_some_and(|b| matches!(b, b'\r' | b'\n'))
    {
        output.bytes.0.pop();
    }
    STANDARD
        .decode(&output.bytes.0)
        .map(Some)
        .map_err(|_| "Secret Service record is invalid".into())
}
pub fn write(namespace: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
    write_with(OsStr::new("secret-tool"), namespace, key, bytes)
}
fn write_with(program: &OsStr, namespace: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > LIMIT / 2 {
        return Err("credential exceeds Secret Service record limit".into());
    }
    let output = run(
        program,
        &attributes("store", namespace, key),
        Some(STANDARD.encode(bytes).into_bytes()),
        DEADLINE,
    )?;
    if output.is_some_and(|o| o.success) {
        Ok(())
    } else {
        Err(UNAVAILABLE.into())
    }
}
pub fn delete(namespace: &str, key: &str) -> Result<(), String> {
    delete_with(OsStr::new("secret-tool"), namespace, key)
}
fn delete_with(program: &OsStr, namespace: &str, key: &str) -> Result<(), String> {
    match run(
        program,
        &attributes("clear", namespace, key),
        None,
        DEADLINE,
    )? {
        // No executable means no native store on this host. File cleanup remains usable.
        None => Ok(()),
        Some(output) if output.success || output.absent => Ok(()),
        _ => Err(UNAVAILABLE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn script(root: &std::path::Path, body: &str) -> std::path::PathBuf {
        let program = root.join("secret-tool-fixture");
        std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        program
    }
    #[test]
    fn secret_service_cli_roundtrip_uses_stdin_and_missing_backend_does_not_block_logout() {
        let root = tempfile::tempdir().unwrap();
        let p = script(
            root.path(),
            r#"dir=$(dirname "$0")
printf '%s\n' "$@" > "$dir/args"
case "$1" in
 store) cat > "$dir/record" ;;
 lookup) if test -f "$dir/record"; then cat "$dir/record"; printf '\n'; else exit 1; fi ;;
 clear) rm -f "$dir/record" ;;
esac"#,
        );
        assert!(read_with(p.as_os_str(), "test", "key").unwrap().is_none());
        write_with(p.as_os_str(), "test", "key", b"synthetic\0binary").unwrap();
        assert!(
            !std::fs::read_to_string(root.path().join("args"))
                .unwrap()
                .contains("synthetic")
        );
        assert_eq!(
            read_with(p.as_os_str(), "test", "key").unwrap().unwrap(),
            b"synthetic\0binary"
        );
        delete_with(p.as_os_str(), "test", "key").unwrap();
        assert!(read_with(p.as_os_str(), "test", "key").unwrap().is_none());
        delete_with(root.path().join("missing").as_os_str(), "test", "key").unwrap();
        assert!(
            write_with(
                root.path().join("missing").as_os_str(),
                "test",
                "key",
                b"synthetic"
            )
            .is_err()
        );
    }
    #[test]
    fn secret_service_timeout_is_bounded_and_diagnostics_never_echo_output() {
        let root = tempfile::tempdir().unwrap();
        let p = script(root.path(), "exec sleep 10");
        let started = std::time::Instant::now();
        assert!(run(p.as_os_str(), &[], None, Duration::from_millis(50)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        let p = script(root.path(), "echo synthetic-secret >&2; exit 2");
        let error = read_with(p.as_os_str(), "test", "key").unwrap_err();
        assert!(!error.contains("synthetic"));
    }
}
