# CodebaseAgent

CodebaseAgent 是一个面向任意本地代码库的只读代码理解 Agent 实践工程。

它接收一个代码库根目录和一个源码问题，通过有界、可审计的工具调用收集证据，最终输出带相对路径和行号的解释。Codex 是后续的重要对照样本，但不是本项目的运行依赖或硬编码服务对象。

## 当前状态

当前阶段、是否存在活动切片及重新进入实践的条件见 [Current Status](docs/STATUS.md)。

## 从哪里开始

- 第一次了解项目：继续阅读 [Mission](docs/MISSION.md)，再查看 [Current Status](docs/STATUS.md)。
- Agent 或自动化工具准备工作：先遵守 [AGENTS.md](AGENTS.md)，由它按任务路由所需文档。
- 查找某份文档的职责：[Documentation Guide](docs/README.md)。
- 查看当前已实现能力及其验证入口：[Capability Index](docs/capabilities/README.md)。
- 查看测试用微型代码库：[Fixture Repositories](tests/fixtures/repositories/README.md)。
- 追溯阶段总结、旧计划与验收记录：[Archive](docs/archive/README.md)。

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
│  ├─ TURN_CONTROL_CONTRACT.md
│  ├─ PERSISTENCE_CONTRACT.md
│  ├─ REPOSITORY_CONTRACT.md
│  ├─ INTERFACE_CONTRACT.md
│  ├─ ARCHITECTURE.md
│  ├─ PRACTICE_PLAN.md
│  ├─ capabilities/         # 已实现能力及回归证据
│  ├─ archive/              # 阶段总结、旧计划与验证快照
│  └─ CODEX_RELATIONSHIP.md
├─ src/
│  ├─ lib.rs
│  ├─ agent/          Turn、Step 和模型—工具循环
│  ├─ repository/     Repository Binding、路径与只读访问
│  ├─ model/          Model 契约与真实模型适配
│  ├─ tools/          ToolSpec、Registry 和通用只读工具
│  ├─ history/        Session 运行态对话事实与 Call/Output
│  ├─ thread_store.rs 持久 Thread JSONL 与恢复投影
│  ├─ conversation_catalog.rs 托管会话目录
│  ├─ main.rs         组合入口、CLI 参数与命令投影
│  └─ tui.rs          M4 本地观测交互面
└─ tests/
   ├─ support/        测试专用确定性 Model 替身
   └─ fixtures/repositories/
      ├─ README.md
      ├─ rust-sample/
      └─ cpp-sample/
```

这些目录表达责任边界，不代表必须立即为每个目录创建复杂抽象或独立 crate。

## 当前使用方式

本节开发命令均在 `CodebaseAgent/` 工程目录执行。从 AgentLab 顶层开始时，先运行 `cd .\CodebaseAgent`。程序从进程当前目录读取 `.env.local`；`--repo` 单独指定要分析的目标代码库，不改变配置读取目录。

当前保留两条主要路径：离线确定性验证用于检查 Harness 行为，托管 TUI 用于绑定真实仓库进行交互和压力测试。`ask`、`trace`、显式 `tui` 与底层 `thread` 子命令不是日常启动流程；需要机器可读 Trace、Thread 检查或显式 checkpoint 时，从 [CLI Views Capability](docs/capabilities/cli-views.md) 查找相应操作入口。

### 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

上下文扩展项另提供两个显式线上诊断入口：`cargo run --example deepseek_token_calibration` 比较 adapter 估算与 Provider usage，`cargo run --example deepseek_compaction_quality` 用纯虚构数据检查摘要事实保留。两者都会调用外部 DeepSeek，默认测试和日常启动不会运行它们；规模恢复回归可离线运行 `cargo test --test history_display_scale`。

### 托管 TUI

先在进程环境中设置 `DEEPSEEK_API_KEY`，或在项目根目录创建已被 Git 忽略的 `.env.local`：

```text
DEEPSEEK_API_KEY=你的本地密钥
```

未配置命名模型时默认仍使用DeepSeek；配置服务与模型profile后，可选择本地或其他兼容服务。`config.example.json`提供DeepSeek、Strata Chat和`strata-responses`示例，不含密钥。支持显式`chat_completions`与`responses`协议，首版Responses支持关闭思考的文本与函数调用，详细边界见[模型服务契约](docs/MODEL_SERVICE_CONTRACT.md)。配置一次默认profile后日常启动无需重复填写地址；临时选择使用`--profile <name>`。本地none认证无需设置API key。

```powershell
cargo cba D:\path\to\repository --profile strata
cargo run -- ask --profile strata --repo D:\path\to\repository "请读取代码并说明程序入口"
```

模型profile包含远端模型ID、协议、实际上下文窗口、输出上限/预留与压缩阈值；主推理和自动压缩使用同一profile。profile与旧`--model`覆盖不能混用。服务地址填写API根地址（例如`http://127.0.0.1:8081/v1`）；服务端窗口也须匹配配置。完整清理、接入、测试及来回切换步骤见[人工测试流程](docs/model-service-testing.md)。

托管TUI空闲时可按F4或提交`/models`（别名`/model`）打开模型列表。F4保留正在编辑的草稿；选择其他profile后保留同一Thread历史，重新建立Session，主推理与压缩一并切换。当前项确认不重复切换，缺少凭据会显示原因，运行中拒绝切换。选择只在本进程保持，重启按配置默认值；显式`tui`入口使用`--profile`重启选择。

从本工程运行时，用 `--repo` 指定只读目标仓库：

```powershell
cargo cba D:\path\to\repository
```

`cargo cba <path>` 是本工程提供的本地 Cargo 别名，等价于 `cargo run -- --repo <path>`；不修改系统 `PATH`，也不需要全局安装。原始命令仍然可用。

应用启动时自动读取进程当前目录的 `config.json`，与 `.env.local` 的位置规则一致；不会根据 `--repo` 搜索目标仓库配置。首次配置可复制 `config.example.json` 为 `config.json`，之后直接修改本地文件并重启，启动命令无需附加调度参数：

```json
{
  "tools": {
    "parallel_limit": 2,
    "execution_capacity": 2
  }
}
```

`parallel_limit` 是批次并行上限，默认 2，改成 1 即串行；`execution_capacity` 包含取消后尚未退出的旧工作，省略时为 `max(2, parallel_limit)`。两者必须为正整数，执行容量不能小于批次上限。文件缺失使用默认值；格式、未知字段或数值错误会明确报错，不悄悄忽略。配置在启动时读取一次，适用于 CLI、TUI 和恢复会话，不写入 Thread 日志。托管 TUI 切换会话继续共享实际执行容量。`config.json` 已被 Git 忽略，模板不含密钥；凭据仍放在环境变量或 `.env.local` 中。

未配置模型profile的DeepSeek默认容量为1M context window、64K输出预留、800K自动压缩阈值；配置profile时使用该profile容量。需要快速验收自动压缩时，显式打开调试profile（只向下收紧，不扩大模型窗口）：

```powershell
cargo cba D:\path\to\repository --debug-compact
```

调试 profile 使用 64K context window、4K 输出预留、50K 自动压缩阈值；开关只影响本次进程，省略后立即恢复正常 profile。

也可以绑定随项目提供的微型 fixture 做一次可重复的 TUI 走查：

```powershell
cargo cba tests\fixtures\repositories\rust-sample
```

安装后的可执行程序可以在目标仓库目录直接启动；不指定 `--repo` 时绑定进程当前目录：

```powershell
codebase-agent
codebase-agent --repo D:\path\to\repository
```

启动后先显示空白页；首个普通问题提交前不会创建 Thread。持久会话保存在平台应用数据目录而不是目标仓库，并按规范化 workspace 隔离。

输入 `/` 会显示按前缀筛选的本地命令候选；方向键选择，`Enter` 先填入候选，完整命令再次按 `Enter` 执行。日常只需记住：

- `/sessions`：打开当前 workspace 的会话列表，查看 History 数量和最近活动时间；方向键选择、`Enter` 切换、连续两次 `d` 确认删除、`Esc` 取消。
- `/new`：进入新的空白会话。

TUI 操作：

- 问题框中使用 `Enter` 提交；Turn 运行期间不能提交下一问题，完成后继续使用同一 Session。
- 问题框保持焦点时，`PageUp`/`PageDown` 翻阅 Conversation，`Ctrl+Home`/`Ctrl+End` 跳到首尾。
- `Tab` 只在问题框和 Timeline 之间切换；Timeline 中使用方向键选择事件，`Enter` 展开本地工具详情，`PageUp`/`PageDown` 滚动详情。
- 鼠标滚轮按指针所在的 Conversation、Timeline 或 Local detail 区域操作。
- `Ctrl+Q` 只在没有运行中 Turn 时正常退出。
- Turn 运行中按 `Esc` 请求取消；已提交的结果保留，取消收尾后可继续提问。
- `Ctrl+C` 退出 TUI；若 Turn 尚未结束，持久 Thread 下次打开时按中断恢复，不伪造已完成取消。

顶部状态区在首次模型请求前显示等待容量测量；之后常驻显示当前 token、可用输入容量、自动压缩阈值、容量百分比、`Estimated/Hybrid` 来源及接近阈值或压缩状态。接近阈值时会说明自动压缩将在阈值执行，并明确 `/new` 会创建空白会话。该区域只显示计数和状态，不展示模型上下文正文。

从 `/sessions` 恢复旧会话时，模型使用最近有效 checkpoint 摘要及其后事实重建上下文；没有 checkpoint 时使用完整有效历史。Conversation 显示可滚动的持久时间线，包括旧 Session 消息、checkpoint 分割线和恢复状态；可浏览的旧消息不因此重新进入模型上下文。界面显示模型可见 History 条目数、新 SessionId 和本次恢复动作，Conversation 不显示 checkpoint 摘要正文或工具输出正文。

## 边界与进一步阅读

Agent 通过 `list_files` 查看单层目录，通过 `find_files` 递归发现路径，通过 `search_text` 和 `read_file` 收集内容证据。列表与文件发现支持有界分页。工具始终限于绑定仓库，不修改目标仓库、不执行 Shell 或编译测试。持久恢复、自动压缩及工具并行的可用入口见 [Capability Index](docs/capabilities/README.md)；产品化客户端和 Subagent 不在当前范围。完整范围见 [Mission](docs/MISSION.md)，稳定语义见 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md)。
