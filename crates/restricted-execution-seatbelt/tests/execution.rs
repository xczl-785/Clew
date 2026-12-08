#![cfg(target_os = "macos")]
//! Real Seatbelt observations in fresh temporary fixtures. These tests use the
//! fixed system sandbox-exec and never retry a rejected launch without a sandbox.

use restricted_execution_seatbelt::execution::{Execution, Snapshot, StartError, StopReason};
use restricted_execution_seatbelt::protocol::ExecutionFact;
use restricted_execution_seatbelt::request::{
    Environment, ExecutionRequest, FileSystemPolicy, NetworkMode,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-seatbelt-native-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn request(&self, argv: Vec<String>) -> ExecutionRequest {
        ExecutionRequest {
            argv,
            cwd: self.0.to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec![
                "PATH=/usr/bin:/bin:/usr/sbin:/sbin".into(),
                format!("TMPDIR={}", self.0.display()),
            ]),
            filesystem: FileSystemPolicy {
                readwrite: vec![self.0.to_string_lossy().into_owned()],
                broad_read: true,
                include_platform_defaults: true,
                include_temp: false,
                ..Default::default()
            },
            network: NetworkMode::Deny,
        }
    }
    fn shell(&self, script: &str) -> ExecutionRequest {
        self.request(vec!["/bin/sh".into(), "-c".into(), script.into()])
    }
    fn start(&self, request: &ExecutionRequest, limit: usize) -> Execution {
        Execution::start(Path::new("/usr/bin/sandbox-exec"), request, limit).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn finish(execution: &mut Execution) -> Snapshot {
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        let snapshot = execution.observe(Duration::from_millis(20)).unwrap();
        if snapshot.resources_reclaimed {
            return snapshot;
        }
        assert!(
            Instant::now() < until,
            "bounded native completion failed: {snapshot:?}"
        );
    }
}

#[test]
fn argv_cwd_and_explicit_environment_survive_the_real_launcher() {
    let fixture = Fixture::new();
    let mut execution = fixture.start(
        &fixture.request(vec![
            "/usr/bin/printf".into(),
            "<%s>\n".into(),
            "a b".into(),
            "a\"b".into(),
            "中".into(),
            "".into(),
        ]),
        4096,
    );
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert_eq!(snapshot.stop_reason, Some(StopReason::Completed));
    assert_eq!(
        String::from_utf8(snapshot.stdout.bytes).unwrap(),
        "<a b>\n<a\"b>\n<中>\n<>\n"
    );
    let mut request = fixture.shell("printf '%s\\n' \"$PWD\" \"$ONLY\"; /usr/bin/env");
    request.environment = Environment::Explicit(vec!["ONLY=explicit-value".into()]);
    let mut execution = fixture.start(&request, 4096);
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    let text = String::from_utf8(snapshot.stdout.bytes).unwrap();
    assert!(text.starts_with(&format!("{}\nexplicit-value\n", fixture.0.display())));
    assert!(text.contains("ONLY=explicit-value\n"));
    assert!(!text.contains("HOME="));
}

#[test]
fn alternate_launcher_is_rejected_and_business_exit_one_is_a_root_fact() {
    let fixture = Fixture::new();
    assert!(matches!(
        Execution::start(Path::new("/bin/sh"), &fixture.shell("exit 0"), 100),
        Err(StartError::HelperUnavailable)
    ));
    let mut execution = fixture.start(
        &fixture.shell("printf stdout; printf stderr >&2; exit 1"),
        100,
    );
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(1));
    assert_eq!(snapshot.stdout.bytes, b"stdout");
    assert_eq!(snapshot.stderr.bytes, b"stderr");
}

#[test]
fn dual_streams_are_drained_beyond_head_and_ring_limits() {
    let fixture = Fixture::new();
    let mut execution = fixture.start(
        &fixture.shell("(printf '%080000d' 0) & (printf '%080000d' 0 >&2) & wait"),
        31,
    );
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert_eq!(snapshot.stdout.bytes.len(), 31);
    assert_eq!(snapshot.stderr.bytes.len(), 31);
    assert!(snapshot.stdout.truncated && snapshot.stderr.truncated);
    let output = execution.take_output(usize::MAX);
    for stream in [output.stdout, output.stderr] {
        assert_eq!(stream.bytes.len(), 65536);
        assert_eq!(stream.start_offset, 80000 - 65536);
        assert_eq!(stream.end_offset, 80000);
        assert_eq!(stream.available_end_offset, 80000);
        assert!(stream.dropped.is_some());
        assert!(!stream.read_failed);
    }
    assert!(execution.take_output(usize::MAX).stdout.bytes.is_empty());
}

#[test]
fn cancellation_timeout_and_root_exit_cleanup_cover_the_original_group() {
    let fixture = Fixture::new();
    for timed_out in [false, true] {
        let mut execution = fixture.start(&fixture.shell("trap '' TERM; sleep 30 & wait"), 4096);
        assert!(
            !execution
                .observe(Duration::from_millis(30))
                .unwrap()
                .resources_reclaimed
        );
        if timed_out {
            execution.timeout().unwrap();
        } else {
            execution.cancel().unwrap();
        }
        let snapshot = finish(&mut execution);
        assert_eq!(
            snapshot.stop_reason,
            Some(if timed_out {
                StopReason::TimedOut
            } else {
                StopReason::Cancelled
            })
        );
        assert!(matches!(snapshot.fact, ExecutionFact::RootExited(_)));
    }
    let mut execution = fixture.start(
        &fixture.shell("sleep 30 & printf parent-done; exit 0"),
        4096,
    );
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert_eq!(snapshot.stdout.bytes, b"parent-done");
}

struct DetachedPid(libc::pid_t);
impl Drop for DetachedPid {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.0, libc::SIGKILL);
        }
    }
}

#[test]
fn detached_descendant_is_outside_reclamation_scope_but_keeps_its_sandbox() {
    let fixture = Fixture::new();
    let denied = fixture.0.join("denied");
    fs::write(&denied, b"secret").unwrap();
    let pidfile = fixture.0.join("detached.pid");
    let result = fixture.0.join("detached-result");
    let script = r#"use POSIX qw(setsid); my $pid=fork(); defined($pid) or die 'fork';
if ($pid==0) { setsid()>=0 or die 'setsid'; open STDOUT,'>','/dev/null'; open STDERR,'>','/dev/null';
open my $f,'>',$ARGV[0] or die 'pidfile'; print $f "$$\n"; close $f;
my $allowed=open my $secret,'<',$ARGV[1]; open my $r,'>',$ARGV[2] or die 'result'; print $r ($allowed?'read-allowed':'read-denied'); close $r; sleep 30; POSIX::_exit(0); }
my $until=time()+4; while(!-e $ARGV[0] && time()<$until) { select undef,undef,undef,0.01; } print "parent-done\n";"#;
    let mut request = fixture.request(vec![
        "/usr/bin/perl".into(),
        "-e".into(),
        script.into(),
        pidfile.to_string_lossy().into_owned(),
        denied.to_string_lossy().into_owned(),
        result.to_string_lossy().into_owned(),
    ]);
    request
        .filesystem
        .denied
        .push(denied.to_string_lossy().into_owned());
    let mut execution = fixture.start(&request, 4096);
    let until = Instant::now() + Duration::from_secs(5);
    let detached = loop {
        if let Ok(pid) = fs::read_to_string(&pidfile)
            .and_then(|text| text.trim().parse::<i32>().map_err(std::io::Error::other))
        {
            break DetachedPid(pid);
        }
        assert!(
            Instant::now() < until,
            "detached fixture did not publish PID"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert_eq!(
        unsafe { libc::kill(detached.0, 0) },
        0,
        "explicit scope must not be mistaken for whole-tree cleanup"
    );
    let until = Instant::now() + Duration::from_secs(2);
    while !result.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(result).unwrap(), "read-denied");
}

#[test]
fn explicit_spawn_does_not_leak_an_inheritable_host_descriptor() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let fixture = Fixture::new();
    let host_file = fs::File::create(fixture.0.join("host-only-fd")).unwrap();
    // F_DUPFD deliberately creates a descriptor without CLOEXEC. The launcher's
    // explicit policy must close it, independently of Rust's usual FD defaults.
    let duplicate = unsafe { libc::fcntl(host_file.as_raw_fd(), libc::F_DUPFD, 200) };
    assert!(duplicate >= 200);
    let inherited = unsafe { OwnedFd::from_raw_fd(duplicate) };
    let script =
        "my $fd=$ARGV[0]; if(open my $f, '>&='.$fd) { print 'leaked'; } else { print 'closed'; }";
    let request = fixture.request(vec![
        "/usr/bin/perl".into(),
        "-e".into(),
        script.into(),
        inherited.as_raw_fd().to_string(),
    ]);
    let mut execution = fixture.start(&request, 4096);
    let snapshot = finish(&mut execution);
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert_eq!(snapshot.stdout.bytes, b"closed");
}

#[test]
fn detached_writer_prevents_reclamation_until_its_pipe_closes() {
    let fixture = Fixture::new();
    let pidfile = fixture.0.join("detached-writer.pid");
    let script = r#"use POSIX qw(setsid); my $pid=fork(); defined($pid) or die 'fork';
if($pid==0) { setsid()>=0 or die 'setsid'; open my $f,'>',$ARGV[0] or die 'pidfile'; print $f "$$\n"; close $f; sleep 30; POSIX::_exit(0); }
my $until=time()+4; while(!-e $ARGV[0] && time()<$until) { select undef,undef,undef,0.01; } print "parent-done\n";"#;
    let request = fixture.request(vec![
        "/usr/bin/perl".into(),
        "-e".into(),
        script.into(),
        pidfile.to_string_lossy().into_owned(),
    ]);
    let mut execution = fixture.start(&request, 4096);
    let until = Instant::now() + Duration::from_secs(5);
    let detached = loop {
        if let Ok(pid) = fs::read_to_string(&pidfile)
            .and_then(|text| text.trim().parse::<i32>().map_err(std::io::Error::other))
        {
            break DetachedPid(pid);
        }
        assert!(
            Instant::now() < until,
            "detached writer did not publish PID"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut snapshot = execution.observe(Duration::from_millis(100)).unwrap();
    while !matches!(snapshot.fact, ExecutionFact::RootExited(_)) && Instant::now() < until {
        snapshot = execution.observe(Duration::from_millis(20)).unwrap();
    }
    assert_eq!(snapshot.fact, ExecutionFact::RootExited(0));
    assert!(
        !snapshot.resources_reclaimed,
        "root exit does not prove readers ended"
    );
    execution.cancel().unwrap();
    assert!(
        !execution
            .observe(Duration::from_millis(120))
            .unwrap()
            .resources_reclaimed,
        "group signal does not terminate a detached writer"
    );
    // Explicit fixture cleanup is deliberately distinct from backend ownership.
    drop(detached);
    assert!(finish(&mut execution).resources_reclaimed);
}

#[test]
fn dropping_an_execution_kills_and_reaps_its_direct_child() {
    let fixture = Fixture::new();
    let pidfile = fixture.0.join("owned-root.pid");
    let request = fixture.shell(&format!(
        "printf '%s' \"$$\" > '{}'; sleep 30 & wait",
        pidfile.display()
    ));
    let execution = fixture.start(&request, 4096);
    let until = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        if let Ok(pid) = fs::read_to_string(&pidfile)
            .and_then(|text| text.parse::<i32>().map_err(std::io::Error::other))
        {
            break pid;
        }
        assert!(Instant::now() < until, "owned fixture did not publish PID");
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(execution);
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if unsafe { libc::kill(pid, 0) } == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "direct child must be killed and reaped after Drop"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
