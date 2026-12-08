use super::*;
use std::process::{Command, Output};

fn child(case: &str) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "runtime_entry::tests::runtime_child",
            "--ignored",
            "--nocapture",
        ])
        .env("CLEW_RUNTIME_TEST_CASE", case)
        .env("RUST_MIN_STACK", "1048576")
        .output()
        .unwrap()
}

#[test]
fn runtime_entry_and_tasks_have_their_own_stack_budget() {
    let output = child("success");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("runtime tasks completed"));
}

#[test]
fn runtime_preserves_nonzero_exit_code() {
    assert_eq!(child("failure").status.code(), Some(42));
}

#[test]
fn runtime_resumes_panic_after_unwinding_application_resources() {
    let output = child("panic");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(error.matches("runtime test panic").count(), 1, "{error}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("application guard dropped"));
}

#[test]
#[ignore = "subprocess entry for runtime tests"]
fn runtime_child() {
    let case = std::env::var("CLEW_RUNTIME_TEST_CASE").unwrap();
    let code = run(move || {
        // The factory itself must run on the sized thread, before constructing F.
        assert_eq!(std::thread::current().name(), Some("cba-main"));
        assert_stack_budget();
        async move {
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    println!("application guard dropped");
                }
            }
            let _guard = Guard;
            if case == "panic" {
                panic!("runtime test panic");
            }
            tokio::spawn(async {
                assert_eq!(std::thread::current().name(), Some("cba-worker"));
                assert_stack_budget();
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            })
            .await
            .unwrap();
            tokio::task::spawn_blocking(assert_stack_budget)
                .await
                .unwrap();
            println!("runtime tasks completed");
            if case == "failure" {
                ExitCode::from(42)
            } else {
                ExitCode::SUCCESS
            }
        }
    });
    // Return the application's actual code, rather than libtest's success code.
    let expected = if std::env::var("CLEW_RUNTIME_TEST_CASE").as_deref() == Ok("failure") {
        ExitCode::from(42)
    } else {
        ExitCode::SUCCESS
    };
    assert_eq!(code, expected);
    std::process::exit(if code == ExitCode::SUCCESS { 0 } else { 42 });
}

fn assert_stack_budget() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        }
        let marker = 0_u8;
        let mut low = 0;
        let mut high = 0;
        let mut memory: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // VirtualQuery's AllocationBase includes the reserved (uncommitted) stack.
        unsafe {
            GetCurrentThreadStackLimits(&mut low, &mut high);
            assert_ne!(
                VirtualQuery(
                    (&marker as *const u8).cast(),
                    &mut memory,
                    std::mem::size_of_val(&memory),
                ),
                0
            );
        }
        let reserve = high - memory.AllocationBase as usize;
        assert!(reserve >= THREAD_STACK_BYTES, "thread reserve: {reserve}");
        println!("thread stack reserve: {reserve}");
    }
}
