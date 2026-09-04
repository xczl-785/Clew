# CodebaseAgent

CodebaseAgent 是一个面向任意本地代码库的只读代码理解 Agent 实践工程。

它接收一个代码库根目录和一个源码问题，通过有界、可审计的工具调用收集证据，最终输出带相对路径和行号的解释。Codex 是后续的重要对照样本，但不是本项目的运行依赖或硬编码服务对象。

## 当前状态

项目已经进入增量实现阶段，当前切片及其走查门禁见 [Current Status](docs/STATUS.md)。

## 从哪里开始

- 第一次了解项目：继续阅读 [Mission](docs/MISSION.md)，再查看 [Current Status](docs/STATUS.md)。
- Agent 或自动化工具准备工作：先遵守 [AGENTS.md](AGENTS.md)，由它按任务路由所需文档。
- 查找某份文档的职责：[Documentation Guide](docs/README.md)。
- 查看当前已实现能力及其验证入口：[Capability Index](docs/capabilities/README.md)。
- 查看测试用微型代码库：[Fixture Repositories](tests/fixtures/repositories/README.md)。

README 只提供项目入口，不维护一份与 `AGENTS.md` 竞争的强制阅读顺序。

## 计划目录

```text
CodebaseAgent/
├─ AGENTS.md
├─ README.md
├─ Cargo.toml
├─ docs/
│  ├─ README.md
│  ├─ MISSION.md
│  ├─ STATUS.md
│  ├─ WORKFLOW.md
│  ├─ BEHAVIOR_CONTRACT.md
│  ├─ ARCHITECTURE.md
│  ├─ PRACTICE_PLAN.md
│  └─ CODEX_RELATIONSHIP.md
├─ src/
│  ├─ lib.rs
│  ├─ agent/          Turn、Step 和模型—工具循环
│  ├─ repository/     Repository Binding、路径与只读访问
│  ├─ model/          Model 契约与真实模型适配
│  ├─ tools/          ToolSpec、Registry 和通用只读工具
│  ├─ history/        Session 运行态对话事实与 Call/Output
│  ├─ thread_store.rs 持久 Thread JSONL 与恢复投影
│  └─ interface/      CLI，后续可扩展 TUI 或 Server
└─ tests/
   ├─ support/        测试专用确定性 Model 替身
   └─ fixtures/repositories/
      ├─ README.md
      ├─ rust-sample/
      └─ cpp-sample/
```

这些目录表达责任边界，不代表必须立即为每个目录创建复杂抽象或独立 crate。

## 第一版用户场景

```text
codebase-agent ask --repo <repository-root> "这个项目的启动入口在哪里？"
```

Agent 应当：

1. 只在显式仓库根目录内读取；
2. 使用 `list_files`、`search_text`、`read_file` 收集证据；
3. 记录 FunctionCall 与 FunctionCallOutput；
4. 在证据不足时明确说明未知；
5. 最终回答引用仓库相对路径和行号。

第一版不包含文件修改、Shell、编译执行、TUI、Desktop、Server、自动压缩、并行工具和 Subagent。完整范围见 [Mission](docs/MISSION.md)，具体行为见 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md)。

## 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

## 当前可验证的 DeepSeek 场景

先在进程环境中设置 `DEEPSEEK_API_KEY`，或在项目根目录创建已被 Git 忽略的 `.env.local`：

```text
DEEPSEEK_API_KEY=你的本地密钥
```

CLI 只使用真实 DeepSeek Provider；模型缺省为 `deepseek-v4-flash`，`--provider deepseek` 可省略，也可用 `--model` 覆盖：

```powershell
cargo run -- ask --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
cargo run -- trace --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
```

需要跨进程继续同一个 Thread 时，先显式创建日志；之后每次 `--resume` 都建立新的 Session，并复验日志中保存的仓库绑定：

```powershell
cargo run -- thread create --state research.jsonl --repo tests\fixtures\repositories\rust-sample
cargo run -- thread show --state research.jsonl
cargo run -- ask --resume research.jsonl "继续检查错误处理路径"
cargo run -- thread compact --state research.jsonl --summary-file accepted-summary.md
```

状态文件必须位于绑定仓库之外，避免恢复机制修改只读目标代码库。

恢复会为没有终态的旧 Turn 追加 `Interrupted`；只有 Call、没有 Output 时还会追加 `CallOutcomeUnknown`，并向新 Session 投影明确的未知结果错误，而不会重新执行工具。同一 Thread 同时只允许一个 writer；相邻的 `.lock` 文件只是 OS 锁载体，文件留存不表示旧 Session 仍存在。

每次 Model 请求前会对完整供应商无关请求执行规范 JSON 字节容量检查；CLI 当前显式上限为 256 KiB，这不是 Provider token 估算。超限 Turn 稳定失败且不会调用 Provider。`thread compact` 只接受操作者已确认的完整摘要并追加 checkpoint：旧 JSONL 事实不会删除，下一次恢复的模型投影从摘要和后续事实开始，本阶段不自动生成摘要。

M3.2 提供一个无需 API key 的确定性恢复走查。它逐行输出“遗留崩溃尾部、只读检查、恢复追加、新 Session 的 ModelRequest History、重复恢复”五段观察结果，并保留临时 JSONL 路径供手工查看：

```powershell
cargo run --example m3_2_recovery_walkthrough -- --interactive "这是新 Session 的问题"
```

`--interactive` 会在恢复前、只读检查后和恢复事实写入后暂停；去掉该参数即可自动跑完整段流程。

M3.3 也提供无需 API key 的容量与 checkpoint 走查，依次展示 Provider 前超限、持久失败终态、旧日志仍为前缀，以及新 Session 实际看到的摘要与后续问题：

```powershell
cargo run --example m3_3_context_compaction_walkthrough -- --interactive "checkpoint 后的新问题"
```

真实入口使用 15 秒连接超时、300 秒读取空闲超时、30 秒等待观察阈值和 300 秒单次请求总期限；当前不自动重试。`trace --resume` 会在新 Session 的 Agent 事件前输出本次实际恢复动作；`trace` 仍不会输出用户问题、工具正文、最终回答或凭据。
