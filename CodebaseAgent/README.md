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
│  ├─ MODEL_SERVICE_CONTRACT.md
│  ├─ INTERFACE_CONTRACT.md
│  ├─ ARCHITECTURE.md
│  ├─ PRACTICE_PLAN.md
│  ├─ model-service-testing.md # 当前接入操作与人工测试
│  ├─ proposals/           # 已结束的接入评估与外部校准来源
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

本节开发命令均在`CodebaseAgent/`工程目录执行。从AgentLab顶层开始时，先运行`cd .\CodebaseAgent`。`--repo`指定只读目标代码库，不改变用户级应用配置位置。

当前保留两条主要路径：离线确定性验证用于检查 Harness 行为，托管 TUI 用于绑定真实仓库进行交互和压力测试。`ask`、`trace`、显式 `tui` 与底层 `thread` 子命令不是日常启动流程；需要机器可读 Trace、Thread 检查或显式 checkpoint 时，从 [CLI Views Capability](docs/capabilities/cli-views.md) 查找相应操作入口。

### 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

上下文扩展项另提供两个显式线上诊断入口：`cargo run --example model_token_calibration` 比较估算与 Provider usage，`cargo run --example model_compaction_quality` 用纯虚构数据检查摘要事实保留。两者使用通用配置模型，默认测试和日常启动不会运行它们；规模恢复回归可离线运行 `cargo test --test history_display_scale`。

诊断示例独立于应用配置：运行前设置`MODEL_ID`与`MODEL_BASE_URL`；认证可选`MODEL_API_KEY`，协议可选`MODEL_PROTOCOL`，关闭思考等服务参数可用JSON格式的`MODEL_EXTRA_BODY`。它们只读取进程环境，不加载环境文件。

### 托管 TUI

日常运行`cargo cba <代码库路径>`。F4或`/models`打开工作模型选择器：按用户接入名称分组，可直接输入搜索；Enter选择模型，再选实际可用思考选项，Enter直接使用并回原对话。无思考能力时跳过该页，Esc逐级返回且不改变旧选择。每模型成功使用的思考偏好跨重启记忆，不改启动默认或profile文件中的思考设置；日常状态右侧只显示名称与思考，容量在顶部，完整身份由F3查看；新对话沿用工作模型，恢复旧会话不会自动改模型。历史不兼容时可返回选择或按`n`明确在新对话使用。

`/configure`或选择器F2进入独立接入配置。接入列表`a`新增，首项选择custom、DeepSeek SDK、MiMo API SDK或MiMo Token Plan SDK，再填用户接入名称、认证和地址；Tab/↑↓移动、←→选择，Enter或Ctrl+S保存接入并获取目录。无需先填写完整模型。密钥默认遮蔽，旧密钥不回填，空输入保留原引用；SDK提供默认端点并允许明确覆盖，MiMo API与Token Plan分别保存凭据，不混用。

目录页Enter/空格选择可见模型。首次选到未配置模型时补全参数，Ctrl+S保存返回目录；真实目录没有窗口或输出上限时必须手填，不能猜值。SDK/custom按端点实际能力发现，effort/context/output标明来源；缺项明确未知或文档回退。目录页`a`手动添加、`p`编辑参数、`r`刷新、`s`设启动默认、`t/g`分别测试问答/工具、`f`保存可见性并返回原选择器；接入列表`e`编辑、`d`确认删除。F6展开高级字段。

保存、测试、使用和启动默认相互独立。目录与测试结果分别显示，不把已配置或发现成功当作测试通过；测试最长45秒、Esc取消，不读研究仓库或写研究会话。已获取目录跨重启恢复，日常选择不联网；显式刷新失败保留当前有效资料；更改地址、认证或文件版本后迟到结果不接受。活动Turn不能配置/切换，结束或Esc取消并等收尾后再操作。首次缺凭据保留问题草稿，不创建Thread。

配置页从`/configure`按`c`进入，提供同一文件的打开、重载、备份恢复与明确新建。表单失败保留草稿，模型参数页Ctrl+R可明确重载并保留修改字段，Ctrl+O打开文件；共享接入修改会列受影响模型，下一次保存确认。

使用环境认证时，先在启动程序的进程环境中设置所选变量，例如：

```text
$env:DEEPSEEK_API_KEY='你的本地密钥'
```

托管启动优先`--profile`，其次显式启动默认，无默认时恢复最后成功工作模型及有效思考偏好；失效或无可恢复模型时提示选择，非交互命令提示配置默认或使用`--profile`。`config.example.json`提供具名服务与模型示例，不含密钥；模型ID和容量须按服务实际提供的值填写。支持显式`chat_completions`与`responses`协议，支持文本与函数调用；Chat可按模型设置思考，DeepSeek提供真实档位、MiMo仅启停，自定义需明确兼容声明；Responses仍关闭思考。未知自定义服务可在文件的受限`extra_body`设置不添加厂商参数、`thinking.type=disabled`或`reasoning_effort=none`；明确思考声明在接入F6高级字段配置。详细边界见[模型服务契约](docs/MODEL_SERVICE_CONTRACT.md)。配置默认后日常启动无需重复填写地址；托管界面使用该模型时恢复有效的思考偏好；临时选择使用`--profile <name>`。本地none认证无需API key。

```powershell
cargo cba D:\path\to\repository --profile strata
cargo run -- ask --profile strata --repo D:\path\to\repository "请读取代码并说明程序入口"
```

模型profile包含远端模型ID、协议、实际上下文窗口、输出上限/预留与压缩阈值；主推理和自动压缩使用同一运行快照。服务地址填写API根地址（例如`http://127.0.0.1:8081/v1`）；服务端窗口也须匹配配置。完整接入、测试及来回切换步骤见[人工测试流程](docs/model-service-testing.md)。

托管TUI空闲时可按F4或提交`/models`（别名`/model`）打开模型列表。F4保留正在编辑的草稿；选择其他profile后保留同一Thread历史，重新建立Session，主推理与压缩一并切换。当前项配置已变化时重新选择并Enter应用，不增加二次确认；缺少凭据会显示原因。重启优先显式profile/启动默认，二者未设时恢复最后成功工作模型；显式`tui`入口使用`--profile`重启选择。

从本工程运行时，用 `--repo` 指定只读目标仓库：

```powershell
cargo cba D:\path\to\repository
```

`cargo cba <path>` 是本工程提供的本地 Cargo 别名，等价于 `cargo run -- --repo <path>`；不修改系统 `PATH`，也不需要全局安装。原始命令仍然可用。

应用默认读取固定用户级文件，Windows为`$env:LOCALAPPDATA\CodebaseAgent\config.json`。运行`cargo run -- config path`查看绝对位置；文件不存在时不会创建或改写。可以复制模板到该位置，或通过`--config <文件>`选择独立文件。不会根据启动目录或`--repo`搜索配置，也不合并多份文件。

最后成功工作模型、思考偏好与目录写入所选配置旁的`<配置文件>.model-memory.json`，可删除重建，不是第二份设置；`--config`文件各自隔离。缓存不含明文凭据，地址、类型、认证、模型身份或文件思考策略变化时旧资料不采用；改显示名保留同一稳定身份。缓存损坏或保存失败会提示，模型与配置仍可使用，失效偏好回到配置值。

文件改坏时可以在配置页或CLI明确恢复上一次有效备份：

```powershell
cargo run -- config restore
```

界面和手工编辑共用这份文件。应用自动检测文件变化，也可在配置页显式重载；有效更改更新列表，当前运行配置变化须通过选择器Enter明确应用。坏文件保留上次有效设置并提示修复；表单与文件冲突时保留草稿，不覆盖新版本。应用拒绝写入绑定仓库内的配置。开发阶段只提供新配置入口，旧参数和旧配置导入已移除。

工具设置仍在同一文件：

```json
{
  "tools": {
    "parallel_limit": 2,
    "execution_capacity": 2
  }
}
```

`parallel_limit`是批次并行上限，默认2，改成1即串行；`execution_capacity`包含取消后尚未退出的旧工作，省略时为`max(2, parallel_limit)`。两者必须为正整数，执行容量不能小于批次上限。调度参数只在启动生效，托管TUI切换继续共享实际执行容量。坏配置和读取错误在托管界面提供修复，非交互CLI明确失败。

服务/profile的map key是稳定标识，可选`display_name`用于改展示名。服务`backend`可选`custom`（省略时的值）、`deepseek_sdk`、`mimo_api_sdk`或`mimo_token_plan_sdk`。认证可选`none`、`bearer_env`（`variable`）或`local_credential`（`reference`）；SDK要求密钥来源。Windows本机凭据保存在Credential Manager，配置只含引用；其他平台当前使用环境或无认证。不要把密钥正文写入JSON。缺凭据不等于配置格式无效，提交及备份规则见[模型服务契约](docs/MODEL_SERVICE_CONTRACT.md)。

每个profile使用自身容量。需要快速验收自动压缩时，显式打开调试profile（只向下收紧，不扩大模型窗口）：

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

顶部只有一行：左侧工程名称、中间容量、右侧观察控件。首次请求前显示未测量，测量后显示当前token、可用输入容量与百分比，窄屏缩短不换行；接近阈值或压缩时使用警戒状态。F3提供压缩阈值、`Estimated/Hybrid`来源与详细提示。这里不展示模型上下文正文，`/new`创建空白会话。

从 `/sessions` 恢复旧会话时，模型使用最近有效 checkpoint 摘要及其后事实重建上下文；没有 checkpoint 时使用完整有效历史。Conversation 显示可滚动的持久时间线，包括旧 Session 消息、checkpoint 分割线和恢复状态；可浏览的旧消息不因此重新进入模型上下文。界面显示模型可见 History 条目数、新 SessionId 和本次恢复动作，Conversation 不显示 checkpoint 摘要正文或工具输出正文。

## 边界与进一步阅读

Agent 通过 `list_files` 查看单层目录，通过 `find_files` 递归发现路径，通过 `search_text` 和 `read_file` 收集内容证据。列表与文件发现支持有界分页。工具始终限于绑定仓库，不修改目标仓库、不执行 Shell 或编译测试。持久恢复、自动压缩及工具并行的可用入口见 [Capability Index](docs/capabilities/README.md)；产品化客户端和 Subagent 不在当前范围。完整范围见 [Mission](docs/MISSION.md)，稳定语义见 [Behavior Contract](docs/BEHAVIOR_CONTRACT.md)。
