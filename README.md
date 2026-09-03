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
│  ├─ model/          Model 契约、ScriptedModel 与真实模型适配
│  ├─ tools/          ToolSpec、Registry 和通用只读工具
│  ├─ history/        对话事实、Call/Output 和后续持久化
│  └─ interface/      CLI，后续可扩展 TUI 或 Server
└─ tests/
   ├─ integration/
   └─ fixtures/repositories/
      ├─ README.md
      ├─ rust-sample/
      └─ cpp-sample/
```

这些目录表达责任边界，不代表必须立即为每个目录创建复杂抽象或独立 crate。

## 第一版用户场景

```text
codebase-agent --repo <repository-root> "这个项目的启动入口在哪里？"
```

Agent 应当：

1. 只在显式仓库根目录内读取；
2. 使用 `list_files`、`search_text`、`read_file` 收集证据；
3. 记录 FunctionCall 与 FunctionCallOutput；
4. 在证据不足时明确说明未知；
5. 最终回答引用仓库相对路径和行号。

第一版不包含文件修改、Shell、编译执行、TUI、Desktop、Server、自动压缩、并行工具和 Subagent。完整范围见 [Mission](docs/MISSION.md)，具体行为见 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md)。

## 当前可运行的 M1 场景

M1 目前使用 `ScriptedModel`，只支持 fixture README 中固定的 R1 问题；它用于验证 Harness 的真实文件工具与生命周期，不代表已经接入通用语言模型。

```powershell
cargo run -- ask --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
cargo run -- trace --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
```

`ask` 只显示最终回答；`trace` 只显示 JSONL 事件和结束状态。两条命令在 M1 中分别重新运行同一个确定性场景。

## 当前可验证的 DeepSeek 场景

先在进程环境中设置 `DEEPSEEK_API_KEY`，或在项目根目录创建已被 Git 忽略的 `.env.local`：

```text
DEEPSEEK_API_KEY=你的本地密钥
```

然后显式选择真实 Provider；模型缺省为 `deepseek-v4-flash`，也可用 `--model` 覆盖：

```powershell
cargo run -- ask --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
cargo run -- trace --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
```

真实入口使用 15 秒连接超时、300 秒读取空闲超时、30 秒等待观察阈值和 300 秒单次请求总期限；当前不自动重试。`trace` 仍不会输出用户问题、工具正文、最终回答或凭据。
