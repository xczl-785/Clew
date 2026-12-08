//! Finite fixture roles for mock and native MXC host-death verification.

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use restricted_execution_mxc::{
        execution::{Execution, MAX_REQUEST_BYTES},
        protocol::{Event, write_event},
        request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
    };
    use std::io::{Read, Write};
    use std::os::windows::{io::FromRawHandle, process::CommandExt};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    let args: Vec<_> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("hold") => std::thread::sleep(Duration::from_secs(20)),
        Some("--control") if args.len() == 3 => {
            let raw = args[2].parse::<usize>().map_err(std::io::Error::other)?;
            if raw == 0 || raw == usize::MAX {
                return Err(std::io::Error::other("invalid fixture control handle"));
            }
            let handle = raw as *mut std::ffi::c_void;
            // SAFETY: Execution's launcher passed this owned pipe endpoint.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mut control = unsafe { std::fs::File::from_raw_handle(handle) };
            let mut request = Vec::new();
            std::io::stdin()
                .take(MAX_REQUEST_BYTES as u64 + 1)
                .read_to_end(&mut request)?;
            if request.len() > MAX_REQUEST_BYTES {
                return Err(std::io::Error::other("oversized fixture request"));
            }
            let _: ExecutionRequest =
                serde_json::from_slice(&request).map_err(std::io::Error::other)?;
            write_event(&mut control, Event::Started)?;
            // Ordinary child creation intentionally tests inherited Job membership.
            // No breakaway flags or arbitrary user command are accepted.
            let mut descendant = Command::new(std::env::current_exe()?)
                .arg("hold")
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            println!("owned={},{}", std::process::id(), descendant.id());
            std::io::stdout().flush()?;
            // If the parent-death assertion fails, both fixture roles still end.
            let _ = descendant.wait()?;
        }
        Some("native-tree") => {
            let mut descendant = Command::new(std::env::current_exe()?)
                .arg("hold")
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            println!("owned={},{}", std::process::id(), descendant.id());
            std::io::stdout().flush()?;
            let _ = descendant.wait()?;
        }
        Some("host" | "host-native") => {
            let executable = std::env::current_exe()?;
            let native = args[1] == "host-native";
            let helper = if native {
                executable.with_file_name("mxc-helper.exe")
            } else {
                executable.clone()
            };
            let request = ExecutionRequest {
                argv: vec![
                    executable.to_string_lossy().into_owned(),
                    if native { "native-tree" } else { "hold" }.into(),
                ],
                cwd: std::env::current_dir()?.to_string_lossy().into_owned(),
                environment: Environment::ProfileDefault,
                filesystem: FileSystemPolicy {
                    readonly: vec![
                        executable.parent().unwrap().to_string_lossy().into_owned(),
                        std::env::var("SystemRoot").map_err(std::io::Error::other)?,
                    ],
                    ..Default::default()
                },
                network: NetworkMode::Deny,
            };
            let mut execution =
                Execution::start(&helper, &request, 4096).map_err(std::io::Error::other)?;
            let started = Instant::now();
            let mut announced = false;
            while started.elapsed() < Duration::from_secs(20) {
                let snapshot = execution.observe(Duration::from_millis(20))?;
                if !announced
                    && let Some(line) = std::str::from_utf8(&snapshot.stdout.bytes)
                        .ok()
                        .and_then(|text| text.split_once('\n').map(|(line, _)| line))
                {
                    println!("{}", line.trim_end_matches('\r'));
                    std::io::stdout().flush()?;
                    announced = true;
                }
                if snapshot.resources_reclaimed {
                    return Err(std::io::Error::other(format!(
                        "fixture execution ended before host death: {snapshot:?}"
                    )));
                }
            }
            execution.cancel()?;
            let _ = execution.observe(Duration::from_secs(2))?;
            return Err(std::io::Error::other("fixture host watchdog expired"));
        }
        _ => return Err(std::io::Error::other("unsupported fixture role")),
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows-only lifecycle fixture");
    std::process::exit(2);
}
