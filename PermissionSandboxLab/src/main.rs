use permission_sandbox_lab::{Files, ScenarioRunner, scenarios};

fn show_files(files: &Files) {
    if files.is_empty() {
        println!("    (empty)");
    }
    for (path, contents) in files {
        println!("    {path}: {:?}", String::from_utf8_lossy(contents));
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() > 1 {
        eprintln!("usage: permission-sandbox-lab [turn-grants|partial-failure]");
        std::process::exit(2);
    }
    let scenario = match args.first().map(String::as_str).unwrap_or("turn-grants") {
        "turn-grants" => scenarios::turn_grants(),
        "partial-failure" => scenarios::partial_failure(),
        "--help" | "-h" => {
            println!("cargo run --offline -- [turn-grants|partial-failure]");
            return;
        }
        name => {
            eprintln!("unknown scenario: {name}");
            std::process::exit(2);
        }
    };
    match ScenarioRunner.run(&scenario) {
        Ok(report) => {
            println!("Scenario: {}\n{}", scenario.name, report.trace());
            for call in &report.calls {
                println!(
                    "Call {:?}: {:?}\n  before:",
                    call.identity.call, call.outcome
                );
                show_files(&call.before);
                println!("  after:");
                show_files(&call.after);
            }
            println!("Final virtual files:");
            for (path, contents) in &report.final_files {
                println!("  {path}: {:?}", String::from_utf8_lossy(contents));
            }
        }
        Err(error) => {
            eprintln!("invalid scenario: {error}");
            std::process::exit(2);
        }
    }
}
