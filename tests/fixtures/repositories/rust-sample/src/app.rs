pub fn run() {
    // Reading the callee requires crossing a module boundary.
    let config_name = crate::config::load();
    println!("{config_name}");
}
