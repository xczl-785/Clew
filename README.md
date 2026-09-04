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
- 回顾已经结束的 M1-M3 里程碑：[M1-M3 Recap](docs/M1-M3_RECAP.md)。

README 只提供项目入口，不维护一份与 `AGENTS.md` 竞争的强制阅读顺序。

## 目录职责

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
│  ├─ M1-M3_RECAP.md
│  └─ CODEX_RELATIONSHIP.md
├─ src/
│  ├─ lib.rs
│  ├─ agent/          Turn、Step 和模型—工具循环
│  ├─ repository/     Repository Binding、路径与只读访问
│  ├─ model/          Model 契约与真实模型适配
│  ├─ tools/          ToolSpec、Registry 和通用只读工具
│  ├─ history/        Session 运行态对话事实与 Call/Output
│  ├─ thread_store.rs 持久 Thread JSONL 与恢复投影
│  └─ tui.rs          M4 本地观测交互面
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

第一版不包含文件修改、Shell、编译执行、产品化 TUI、Desktop、Server、自动压缩、并行工具和 Subagent。M4 只增加了用于真实仓库走查的受限本地观测交互面。完整范围见 [Mission](docs/MISSION.md)，具体行为见 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md)。

## 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

## 最小真实模型 quick start

先在进程环境中设置 `DEEPSEEK_API_KEY`，或在项目根目录创建已被 Git 忽略的 `.env.local`：

```text
DEEPSEEK_API_KEY=你的本地密钥
```

显式选择 DeepSeek 并绑定一个只读目标仓库：

```powershell
cargo run -- ask --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
cargo run -- trace --provider deepseek --repo tests\fixtures\repositories\rust-sample "这个程序的可执行入口在哪里，它直接调用哪个函数？"
```

需要连续提问并实时观察执行过程时：

```powershell
cargo run -- tui --provider deepseek --repo tests\fixtures\repositories\rust-sample
```

日常使用可在目标仓库目录直接无参数启动；它会进入空白页，并把持久会话保存在平台应用数据目录而不是目标仓库：

```powershell
codebase-agent
```

也可以从任意目录显式指定托管 workspace：`codebase-agent --repo <repository-root>`。不指定时使用启动进程的当前目录。

输入 `/` 时，输入框上方显示按前缀筛选的本地命令候选；方向键选择，`Enter` 填入候选，完整命令再次按 `Enter` 执行；若已经完整输入命令则直接执行。`/sessions`（也支持 `/session`、`/list`、`/resume`、`/continue`）打开当前 workspace 的会话列表；方向键选择、`Enter` 切换、连续两次 `d` 确认删除、`Esc` 取消。`/new` 与 `/clear` 进入新空白会话，直到首个普通问题提交前都不会创建 Thread。

TUI 默认在问题框输入并以 `Enter` 提交；`Tab` 在问题、对话和时间线间切换。时间线使用方向键选择，`Enter` 按需展开本地工具参数和有界 Output，`PageUp`/`PageDown` 滚动当前正文；Conversation 内容超过可视区域时显示垂直滚动条。Turn 运行时不能提交下一问题；完成后仍使用同一 Session 继续交互。`Ctrl+Q` 只在空闲时正常退出。

需要观察持久 Thread 的恢复时，先执行 `thread create`，再以 `tui --resume <thread.jsonl>` 打开；界面会显示恢复后的模型可见 History 条目数和新 SessionId，并先展示本次实际恢复动作，再展示新 Session 的事件。旧对话正文不会被复制成当前 Session 对话。

Thread 创建与恢复、显式 compaction、确定性 walkthrough、当前限制和其他验证入口统一从 [Capability Index](docs/capabilities/README.md) 查找；稳定行为语义以 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md) 为准。任何 Thread 状态文件都必须放在绑定仓库之外，避免恢复机制修改只读目标代码库。
