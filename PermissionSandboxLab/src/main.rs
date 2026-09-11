use permission_sandbox_lab::{Files, Operation, Outcome, ScenarioRunner, config, rule_store};
use std::path::Path;

fn show_files(files: &Files) {
    if files.is_empty() {
        println!("    (empty)");
    }
    for (path, contents) in files {
        match std::str::from_utf8(contents) {
            Ok(text) => println!("    {path}: {text:?}"),
            Err(_) => println!("    {path}: bytes={contents:?}"),
        }
    }
}

fn content(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => format!("{text:?}"),
        Err(_) => format!("bytes={bytes:?}"),
    }
}

fn show_operation(operation: &Operation) -> String {
    match operation {
        Operation::Read(path) => format!("读取 {path}"),
        Operation::Write(path, bytes) => format!("写入 {path}，内容 {}", content(bytes)),
        Operation::Append(path, bytes) => format!("追加 {path}，内容 {}", content(bytes)),
        Operation::Copy { from, to } => format!("复制 {from} → {to}"),
        Operation::Network(host) => format!("模拟网络访问 {host}"),
    }
}

fn explanation(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::ResourceForbidden => "不可覆盖的资源禁令阻止本次命令，未开始执行",
        Outcome::Success => "执行成功",
        Outcome::PolicyDenied => "命令被策略禁止，未开始执行",
        Outcome::ApprovalDisabled => "需要批准，但审批制度为 never",
        Outcome::ApprovalDenied => "模拟审批答复拒绝了本次请求",
        Outcome::ReviewerMissing => "需要审批，但没有匹配命令和申请的模拟答复",
        Outcome::SandboxDenied => "执行到该步骤时资源权限不足，前序副作用保留",
        Outcome::ExecutionFailed => "普通执行失败；检查文件、故障注入与残留内容",
        Outcome::ExecutionUnknown => "操作结果未知；可能已有副作用，交还调用者核验，不自动重试",
        Outcome::CreateFailed => "模拟进程创建失败",
        Outcome::InvalidGrant => "批准范围或持久规则不符合本次申请",
        Outcome::InvalidInput => "调用输入无效，检查恢复步骤和故障配置",
        Outcome::RuleSaveFailed => "持久规则保存失败，未生效且未开始执行",
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let default = "config.local.toml";
    let path = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--help" | "-h"] => {
            println!(
                "权限模拟实验：编辑 TOML，重新运行即可观察结果。\n  --init [文件]       创建带注释的配置（默认 config.local.toml，不覆盖已有文件）\n  [文件]              读取配置，默认 config.local.toml\n  --config 文件       同上\n  --check 文件        仅校验配置，不执行或读取持久规则\n示例：cargo run --offline -- configs/playground.toml"
            );
            return Ok(());
        }
        ["--init"] => {
            config::initialize(Path::new(default))?;
            println!("已创建 {default}；编辑后运行 cargo run --offline");
            return Ok(());
        }
        ["--init", path] => {
            config::initialize(Path::new(path))?;
            println!("已创建 {path}");
            return Ok(());
        }
        ["--check", path] => {
            config::load(Path::new(path))?;
            println!("配置有效：{path}");
            return Ok(());
        }
        [] => default.to_string(),
        ["--config", path] => path.to_string(),
        [path] if !path.starts_with('-') => path.to_string(),
        _ => return Err("参数不正确；使用 --help 查看用法".into()),
    };
    if path == default && !Path::new(&path).exists() {
        return Err("找不到 config.local.toml；先运行 cargo run --offline -- --init，或指定 configs/playground.toml".into());
    }
    let experiment = config::load(Path::new(&path))?;
    let scenario = &experiment.scenario;
    println!(
        "配置：{path}\n实验：{}\n默认 Profile：{:?}\nExecPolicy：{:?}\n审批制度：{:?}",
        scenario.name, scenario.profile, scenario.policy, scenario.approval_policy
    );
    println!("不可覆盖资源禁令：{:?}", scenario.denied);
    println!("初始虚拟文件：");
    show_files(&scenario.initial);
    for (turn, calls) in scenario.turns.iter().enumerate() {
        for (call, input) in calls.iter().enumerate() {
            println!(
                "T{} 调用 {}，cwd={}\n  申请：{:?}；原因：{}；故障：{:?}",
                turn + 1,
                call + 1,
                input.command.cwd,
                input.requested,
                input.reason,
                input.fault
            );
            for (step, operation) in input.command.operations.iter().enumerate() {
                println!("  步骤 {}：{}", step + 1, show_operation(operation));
            }
        }
    }
    println!(
        "模拟审批答复：{:?}\n恢复规则：{:?}",
        scenario.reviewer, scenario.recovery
    );
    let report = if let Some(path) = experiment.rule_store {
        println!("持久规则文件：{}", path.display());
        ScenarioRunner.run_with_rule_store(scenario, &mut rule_store::FileRuleStore(path))?
    } else {
        println!("本次内存操作规则：{:?}（运行结束后丢弃）", experiment.rules);
        ScenarioRunner
            .run_with_rule_store(scenario, &mut rule_store::MemoryRuleStore(experiment.rules))?
    };
    println!(
        "\n执行过程（trace 中操作下标从 0 开始）：\n{}",
        report.trace()
    );
    for call in &report.calls {
        println!("\n结果解释：{}", explanation(&call.outcome));
        for attempt in &call.attempts {
            println!(
                "  Attempt {:?}: {:?}; 模式 {:?}; 实际权限 {:?}",
                attempt.identity.attempt, attempt.outcome, attempt.mode, attempt.effective
            );
            println!("    尝试前：");
            show_files(&attempt.before);
            println!("    尝试后：");
            show_files(&attempt.after);
        }
        println!(
            "Call {:?}: {:?}; 失败步骤（从 1 开始）：{:?}\n  执行前：",
            call.identity.call,
            call.outcome,
            call.failed_operation.map(|i| i + 1)
        );
        show_files(&call.before);
        println!("  执行后：");
        show_files(&call.after);
    }
    println!("最终虚拟文件：");
    show_files(&report.final_files);
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("错误：{error}");
        std::process::exit(2);
    }
}
