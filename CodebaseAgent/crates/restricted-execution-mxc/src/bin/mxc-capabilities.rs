//! Explicit capability probe: loads system APIs and may create/close an empty
//! security environment. Never starts a workload or invokes a legacy backend.
#[cfg(windows)]
fn main() {
    use appcontainer_common::base_container_runner::BaseContainerRunner;
    use learning_mode_windows::SecurityEnvironmentApi;
    match SecurityEnvironmentApi::load() {
        Ok(api) => {
            println!("api_load=available");
            println!("deny_paths={:?}", api.supports_deny_paths());
            let usable = BaseContainerRunner::is_process_security_environment_usable();
            println!("psec_create_close={usable}");
            if !usable {
                std::process::exit(3);
            }
        }
        Err(error) => {
            println!("api_load=unavailable: {error}");
            std::process::exit(3);
        }
    }
}
#[cfg(not(windows))]
fn main() {
    println!("platform=unsupported");
    std::process::exit(3);
}
