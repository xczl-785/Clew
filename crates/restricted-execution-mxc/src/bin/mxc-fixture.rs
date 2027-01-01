//! Bounded, controllable fixture for this project's execution tests.
use std::io::Write;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("echo") => {
            println!("{}", serde_json::to_string(&args[2..]).unwrap());
            println!(
                "sentinel={}",
                std::env::var("MXC_TEST_SENTINEL").unwrap_or_default()
            );
        }
        Some("write") => {
            for path in &args[2..] {
                match std::fs::write(path, b"fixture") {
                    Ok(()) => println!("written"),
                    Err(e) => {
                        println!("denied:{:?}", e.kind());
                        std::process::exit(17);
                    }
                }
            }
        }
        Some("hold") => std::thread::sleep(Duration::from_secs(20)),
        Some("snapshot-read") => {
            // Output is just a handshake; only the private channel establishes start.
            println!("snapshot-ready");
            std::io::stdout().flush().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !std::path::Path::new(&args[2]).exists() {
                if std::time::Instant::now() > deadline {
                    std::process::exit(24);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            println!("root-list={}", std::fs::read_dir(&args[3]).is_ok());
            for (index, path) in args[4..].iter().enumerate() {
                println!("read-{index}={}", std::fs::read(path).is_ok());
            }
            println!(
                "write-last={}",
                std::fs::write(args.last().unwrap(), b"unexpected write").is_ok()
            );
        }
        Some("read") => match std::fs::read(&args[2]) {
            Ok(bytes) => println!("read:{}", String::from_utf8_lossy(&bytes)),
            Err(error) => {
                println!("read-error:{:?}", error.kind());
                std::process::exit(18);
            }
        },
        Some("child-write") => {
            let code = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("write")
                .args(&args[2..])
                .status()
                .unwrap()
                .code()
                .unwrap_or(21);
            std::process::exit(code);
        }
        Some("tree") => {
            // This fixture deliberately exits before its bounded child: the
            // tested job owner, rather than this root, must reclaim it.
            #[allow(clippy::zombie_processes)]
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("hold")
                .spawn()
                .unwrap();
            println!("descendant={}", child.id());
        }
        Some("flood") => {
            let bytes = vec![b'x'; 262144];
            std::io::stdout().write_all(&bytes).unwrap();
            std::io::stderr().write_all(&bytes).unwrap();
        }
        Some("exit-one") => std::process::exit(1),
        Some("connect") => {
            let address = args[2].parse().unwrap();
            match std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
                Ok(_) => println!("connected"),
                Err(error) => {
                    println!("blocked:{:?}", error.kind());
                    std::process::exit(19);
                }
            }
        }
        Some("listen") => match std::net::TcpListener::bind(&args[2]) {
            Ok(_) => println!("listening"),
            Err(error) => {
                println!("blocked:{:?}", error.kind());
                std::process::exit(19);
            }
        },
        #[cfg(windows)]
        Some("--control") => mock_helper(&args),
        _ => std::process::exit(2),
    }
}

#[cfg(windows)]
fn mock_helper(args: &[String]) {
    use restricted_execution_mxc::protocol::{Event, write_event};
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let handle = args[2].parse::<usize>().unwrap() as *mut std::ffi::c_void;
    assert_ne!(
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) },
        0
    );
    let mut control = unsafe { std::fs::File::from_raw_handle(handle) };
    if let Some(raw) = args
        .windows(2)
        .find(|pair| pair[0] == "--diagnostics")
        .map(|pair| &pair[1])
    {
        let handle = raw.parse::<usize>().unwrap() as *mut std::ffi::c_void;
        assert_ne!(
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) },
            0
        );
        let diagnostic = unsafe { std::fs::File::from_raw_handle(handle) };
        drop(diagnostic);
    }
    if std::env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("mxc-reject-fixture")
    {
        // Deliberately close input without consuming a large request. This is a
        // valid early rejection, not a damaged MXC1 frame.
        write_event(
            &mut control,
            Event::Rejected(restricted_execution_mxc::protocol::Rejection::UnsupportedPolicy),
        )
        .unwrap();
        return;
    }
    // Consume only the fixture request so the parent's input writer finishes.
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
    write_event(&mut control, Event::Started).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("hold")
        .spawn()
        .unwrap();
    println!("descendant={}", child.id());
    write_event(&mut control, Event::Exited(1)).unwrap();
    let _ = child.wait();
}
