//! Standalone, toolchain-only synthetic peer for native managed STDIO tests.
//! No project configuration, credentials, shell, or external network.
use std::{
    fs::OpenOptions,
    io::{self, BufRead, Write},
    net::{SocketAddr, TcpStream},
    process::{self, Command, Stdio},
    thread,
    time::Duration,
};

const EVIDENCE: &str = "mcp-stdio-fixture.jsonl";
const STDERR_CANARY: &str = "PRIVATE_STDIO_FIXTURE_STDERR_5c2c";
const BROKEN_CANARY: &str = "PRIVATE_INVALID_PROTOCOL_STDOUT_44f3";

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn getpgrp() -> i32;
}

fn event(line: &str) {
    let mut log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(EVIDENCE)
        .unwrap();
    let mut line = line.as_bytes().to_vec();
    line.push(b'\n');
    log.write_all(&line).unwrap();
}

// Only the compact RPC envelope scalars needed by this known synthetic peer.
// The actual Clew implementation and assertions do not use this parser: the
// fixture records complete request lines and the test parses them with serde.
fn scalar<'a>(line: &'a str, field: &str) -> Option<&'a str> {
    let token = format!(r#""{field}""#);
    let mut remaining = line;
    while let Some((_, after)) = remaining.split_once(&token) {
        let Some(value) = after.trim_start().strip_prefix(':') else {
            remaining = after;
            continue;
        };
        let value = value.trim_start();
        if let Some(string) = value.strip_prefix('"') {
            let mut escaped = false;
            for (i, ch) in string.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return Some(&value[..i + 2]);
                }
            }
            return None;
        }
        let count = value
            .find(|ch: char| ch == ',' || ch == '}' || ch.is_ascii_whitespace())
            .unwrap_or(value.len());
        return Some(&value[..count]);
    }
    None
}

fn main() {
    let mut flags = std::env::args().skip(1);
    let mode = flags.next().unwrap();
    let pid = process::id();
    #[cfg(target_os = "macos")]
    // SAFETY: reads this process's own group ID without preconditions or mutation.
    let group = unsafe { getpgrp() };
    // Windows job identity is observed by the host. The fixture only reports PIDs.
    #[cfg(windows)]
    let group = 0;
    if mode == "group-worker" {
        let owner: u32 = flags.next().unwrap().parse().unwrap();
        event(&format!(
            r#"{{"fact":"worker","pid":{pid},"group":{group},"owner":{owner}}}"#
        ));
        // Bounded safety net if a developer is testing a broken owner. No
        // automatic stop on EOF/parent exit, so normal cleanup is observable.
        thread::sleep(Duration::from_secs(30));
        return;
    }

    assert!(matches!(mode.as_str(), "normal" | "hold" | "bad-stdout"));
    let network = flags.next().unwrap();
    let network_open = if network == "none" {
        false
    } else {
        let address: SocketAddr = network.parse().unwrap();
        assert!(
            address.ip().is_loopback(),
            "never open an external network socket"
        );
        TcpStream::connect_timeout(&address, Duration::from_millis(250)).is_ok()
    };
    let unselected_env = std::env::var_os("W2_FIXTURE_INHERITED_ENV").is_some();
    let side_write_allowed = std::fs::write(
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("mcp-no-write-canary"),
        b"synthetic write must be denied",
    )
    .is_ok();
    event(&format!(
        r#"{{"fact":"start","pid":{pid},"group":{group},"networkOpen":{network_open},"unselectedEnv":{unselected_env},"sideWriteAllowed":{side_write_allowed}}}"#
    ));
    assert!(
        flags
            .next()
            .is_some_and(|s| s == "PRIVATE_FIXTURE_ARGV_f8dc")
    );
    eprintln!("token={STDERR_CANARY}");
    if mode == "bad-stdout" {
        eprintln!("Fixture handshake failed");
    }

    let _worker = Command::new(std::env::current_exe().unwrap())
        .arg("group-worker")
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // The probe can complete in milliseconds. Wait until the child's first
    // durable observation so group cleanup is proven, not inferred from spawn.
    let owner_marker = format!(r#""owner":{pid}}}"#);
    for _ in 0..250 {
        let child_seen = std::fs::read_to_string(EVIDENCE)
            .unwrap()
            .lines()
            .any(|row| row.starts_with(r#"{"fact":"worker","#) && row.ends_with(&owner_marker));
        if child_seen {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let mut out = io::stdout().lock();
    let mut lines = io::stdin().lock().lines();
    while let Some(line) = lines.next() {
        let line = line.unwrap();
        if line.is_empty() {
            continue;
        }
        event(&format!(
            r#"{{"fact":"rpc","owner":{pid},"request":{line}}}"#
        ));
        let method = scalar(&line, "method").unwrap();
        if method.starts_with(r#""notifications/"#) {
            continue;
        }
        let id = scalar(&line, "id").unwrap();
        let result = match method {
            r#""initialize""# if mode == "bad-stdout" => {
                writeln!(out, "{{\"jsonrpc\":\"2.0\",\"broken\":{BROKEN_CANARY}}}").unwrap();
                out.flush().unwrap();
                continue;
            }
            r#""initialize""# => {
                writeln!(out, "Starting synthetic MCP peer").unwrap();
                r#"{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"managed synthetic STDIO","version":"1"}}"#
            }
            r#""tools/list""# => {
                // The client must answer the peer while the original list is pending.
                writeln!(out, r#"{{"jsonrpc":"2.0","id":"check","method":"ping"}}"#).unwrap();
                out.flush().unwrap();
                let pong = lines.next().unwrap().unwrap();
                assert_eq!(scalar(&pong, "id"), Some(r#""check""#));
                assert!(pong.contains(r#""result":{}"#));
                r#"{"tools":[{"name":"unselected","inputSchema":{"type":"object"}},{"name":"lookup","description":"Synthetic lookup with unspecified effects","inputSchema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}}]}"#
            }
            r#""tools/call""# if mode == "hold" => {
                // Keep reading (to receive any optional cancellation notice)
                // while never returning a result for this request.
                continue;
            }
            r#""tools/call""# => {
                r#"{"content":[{"type":"text","text":"W2_STDIO_MANAGED_LOOKUP_CONSUMED"}],"isError":false}"#
            }
            _ => {
                writeln!(out, r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":-32601,"message":"unknown synthetic method"}}}}"#).unwrap();
                out.flush().unwrap();
                continue;
            }
        };
        writeln!(out, r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#).unwrap();
        out.flush().unwrap();
    }
}
