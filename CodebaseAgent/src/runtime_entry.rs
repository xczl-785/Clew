//! Application async entry. Construct and poll futures on an explicitly sized
//! thread, independently of the OS entry stack and libtest's thread defaults.
use std::{future::Future, process::ExitCode};

// Debug builds retain sizeable async construction/poll frames. Give both the
// block_on caller and Tokio tasks headroom for the same model/proxy/TLS path.
const THREAD_STACK_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn run<F>(application: impl FnOnce() -> F + Send + 'static) -> ExitCode
where
    F: Future<Output = ExitCode>,
{
    let thread = std::thread::Builder::new()
        .name("cba-main".into())
        .stack_size(THREAD_STACK_BYTES)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .thread_name("cba-worker")
                .thread_stack_size(THREAD_STACK_BYTES)
                .enable_all()
                .build()
                .expect("failed to build application runtime");
            // Construct the top-level future here, never on the OS entry stack.
            runtime.block_on(Box::pin(application()))
        })
        .expect("failed to start application runtime thread");
    match thread.join() {
        Ok(code) => code,
        // Preserve panic exit semantics and payload without running the hook twice.
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

#[cfg(test)]
mod tests;
