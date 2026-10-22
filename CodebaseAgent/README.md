# CodebaseAgent

CodebaseAgent 是一个面向任意本地代码库的只读代码理解 Agent 实践工程。

它接收一个代码库根目录和一个源码问题，通过有界、可审计的工具调用收集证据，最终输出带相对路径和行号的解释。Codex 是后续的重要对照样本，但不是本项目的运行依赖或硬编码服务对象。

## 当前状态

当前阶段、是否存在活动切片及重新进入实践的条件见 [Current Status](docs/STATUS.md)。

## 从哪里开始

- 第一次了解项目：继续阅读 [Mission](docs/MISSION.md)，再查看 [Current Status](docs/STATUS.md)。
- Agent 或自动化工具准备工作：先遵守 [AGENTS.md](AGENTS.md)，由它按任务路由所需文档。
- 日常开发、安装更新与启动：使用下方[构建并安装](#构建并安装日常开发主入口)。
- 查找某份文档的职责：[Documentation Guide](docs/README.md)。
- 查看当前已实现能力及其验证入口：[Capability Index](docs/capabilities/README.md)。
- 切换界面语言、维护翻译或新增语言：[国际化](docs/capabilities/internationalization.md)。
- 复跑超大历史恢复与绘制测量：[TUI 性能基准](docs/guides/tui-performance.md)。
- 定位本地日志、开启定向 DEBUG、查询退出健康摘要：[日志使用](docs/guides/LOGGING.md)。
- 查看测试用微型代码库：[Fixture Repositories](tests/fixtures/repositories/README.md)。
- 追溯阶段总结、旧计划与验收记录：[Archive](docs/archive/README.md)。

README 只提供项目入口，不维护一份与 `AGENTS.md` 竞争的强制阅读顺序。

## 目录职责

```text
CodebaseAgent/
├─ AGENTS.md
├─ README.md
├─ Cargo.toml
├─ scripts/                # 开发构建、安装更新与脚本回归
├─ docs/
│  ├─ README.md
│  ├─ MISSION.md
│  ├─ STATUS.md
│  ├─ WORKFLOW.md
│  ├─ PRACTICE_PLAN.md
│  ├─ contracts/            # 行为契约总入口与领域规则
│  ├─ architecture/         # 系统总览与模型/交互详细设计
│  ├─ guides/               # 接入、人工验收与日志排障
│  ├─ capabilities/         # 已实现能力及回归证据
│  ├─ archive/              # 阶段总结、已结束方案/调研与验证快照
│  ├─ assets/               # 辅助图片及用途说明
│  └─ CODEX_RELATIONSHIP.md
├─ crates/responses-protocol/ # 独立 Responses 流校验库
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

下方相对脚本路径以`CodebaseAgent/`工程目录为基准；从AgentLab顶层先运行`cd .\CodebaseAgent`。脚本也可以通过完整路径从任何目录调用。安装后的程序可在目标目录直接启动；`--repo`指定只读目标代码库，不改变用户级应用配置位置。

当前保留两条主要路径：离线确定性验证用于检查 Harness 行为，托管 TUI 用于绑定真实仓库进行交互和压力测试。普通启动与显式 `tui` 共用受管界面；早期 `ask`、`trace` 已退役。需要文件恢复、Thread 检查或显式 checkpoint 时，从 [CLI Views Capability](docs/capabilities/cli-views.md) 查找相应操作入口。

### 构建并安装（日常开发主入口）

首次安装和每次修改后的日常开发构建，统一运行以下脚本。**脚本编译成功后自动更新本机安装程序，不需要再手工复制。** 这是开发期快速安装/更新工具，正式分发的安装体系以后另定。机器需要 Rust/Cargo 及宿主构建工具（Windows MSVC 工具链需要对应 C++ Build Tools）。

Windows PowerShell：

```powershell
.\scripts\dev-install.ps1
```

macOS/Linux（需要 Bash）：

```bash
bash scripts/dev-install.sh
```

默认构建 debug；优化构建使用 `-Release` / `--release`。脚本按自身位置查找源码，以 `Cargo.lock` 锁定依赖，并显式构建当前宿主平台，避免安装交叉编译产物。专用缓存位于 `target/dev-install`，首次运行可能重新编译依赖，以后复用缓存。

安装根目录默认采用 `CARGO_HOME`，未设置时为用户的 `.cargo`，程序位于其 `bin` 子目录；可用 `-InstallRoot <目录>` / `--install-root <目录>` 覆盖。配置、凭据、会话和日志仍由应用使用原有用户数据位置，安装脚本不迁移这些数据。Windows 脚本补齐用户 PATH 和当前 PowerShell 进程 PATH；从子进程执行脚本时，父终端需重新打开才能获得新 PATH。Unix 若 PATH 缺少安装目录，按脚本输出的指令添加；脚本不自动改写 shell 配置文件。

**独立安装已有产物**（例如编译成功，但程序正在运行导致替换失败，关闭后重试）：

```powershell
.\scripts\dev-install.ps1 -SkipBuild
# 对应 release 产物：
.\scripts\dev-install.ps1 -SkipBuild -Release
```

Unix 对应 `bash scripts/dev-install.sh --skip-build [--release]`。该模式只安装本脚本缓存内所选配置的已有产物，不检查源码是否比产物更新；产物不存在则报错。默认模式始终先交给 Cargo 判断是否需要重新编译。

编译失败不会更新旧程序；安装先暂存新文件，再替换目标，替换失败保留旧程序并提示原因。Windows 占用时关闭正在运行的程序后重试，不自动终止会话。脚本报告安装路径并检查 PATH 中是否有同名程序遮蔽本次安装。

原生 `cargo build`、`cargo test`、`cargo clippy` **不会触发安装**；开发交付构建使用上面的统一脚本，检查与测试继续使用原生命令。编辑器若配置构建按钮，应让该任务调用此脚本。隔离验证可加 Windows `-NoPathUpdate`，避免修改 PATH。

脚本自身的隔离回归分别运行 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/tests/dev-install.Tests.ps1` 和 `bash scripts/tests/dev-install.test.sh`；它们模拟编译器并检查真实文件替换，不安装到日常目录，不替代各系统原生构建验证。

安装后，在希望研究的目录启动：

```powershell
cd D:\path\to\repository
codebase-agent
codebase-agent --repo ..\another-repository
```

未指定 `--repo` 时使用启动时的当前目录；相对 `--repo` 也从该目录解析，不自动向上查找 Git 根目录。安装位置与源码位置不参与工作区选择。文件恢复 `tui --resume <file>` 仍采用文件保存的工作区。

脚本提供 Windows 与 Unix 两套入口；非 Windows 的受保护凭据与账号登录仍有应用平台限制，不因提供安装脚本而承诺功能完全一致。

### 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

Windows 的受保护凭据及符号链接验证依赖宿主权限，默认明确忽略，不算通过。具备相应权限时可单独运行（不会使用真实凭据）：

```powershell
cargo test --offline --bin codebase-agent credentials::tests::protected_store_roundtrip_uses_only_a_new_fake_credential -- --ignored --exact
cargo test --offline --bin codebase-agent config_store::tests::repository_aliases_and_auxiliary_symlinks_cannot_bypass_write_guard -- --ignored --exact
cargo test --offline --test repository_binding allows_internal_symlinks_and_rejects_external_symlinks -- --ignored --exact
```

上下文扩展项另提供两个显式线上诊断入口：`cargo run --example model_token_calibration` 比较估算与 Provider usage，`cargo run --example model_compaction_quality` 用纯虚构数据检查摘要事实保留。两者使用通用配置模型，默认测试和日常启动不会运行它们；规模恢复回归可离线运行 `cargo test --test history_display_scale`。

诊断示例独立于应用配置：运行前设置`MODEL_ID`与`MODEL_BASE_URL`；认证可选`MODEL_API_KEY`，协议可选`MODEL_PROTOCOL`，关闭思考等服务参数可用JSON格式的`MODEL_EXTRA_BODY`。它们只读取进程环境，不加载环境文件。

### 托管 TUI

工作过程包含模型实际返回的过程回复和工具调用。Responses 明确标记的过程正文在生成期间逐步显示，完整响应接受后原位确认；Chat 未明确用途时仍在完整响应接受后整段显示。最终回答单独显示。F6 进入活动焦点，选择工作组后用 Enter 或左右键整体展开/收起；组内工具详情可独立展开。手动收起后，新过程文字不会强制展开。模型没有返回过程说明时仍只显示真实运行状态和工具。

新会话首个成功回合后，后台使用当前模型尝试生成一次会话标题，最多增加一次请求；失败保留本地标题，不阻塞对话。手动改名优先，清空标题恢复本地默认且不再自动生成。已完成回合的旧会话不批量补生成。

成功完成一轮后，最后一条回答下用灰色中文显示“耗时 2 分 13 秒”等提示，包含模型、工具、重试及上下文整理，不含排队和编辑时间。耗时独立于回答正文；重开会话可恢复已保存的耗时，旧记录没有该数据时不显示。

运行中可继续编辑：Enter 补充当前任务（Steer），F7 排队等待下一轮，Ctrl+J 或 Shift+Enter 换行。待发内容在输入框上方独立显示，确认记录后进入正式对话。Esc 取消时，尚未记录的 Steer 会在收尾后重新提交；没有此类输入时，Queue 恢复到草稿且不自动发送。未发送的拒绝项可在空闲时按 Ctrl+U 取回草稿。

日常在目标目录运行`codebase-agent`，或用`codebase-agent --repo <代码库路径>`指定目录。F4或`/models`打开工作模型选择器：按用户接入名称分组，可直接输入搜索；Enter选择模型，再选实际可用思考选项，Enter直接使用并回原对话。无思考能力时跳过该页，Esc逐级返回且不改变旧选择。每模型成功使用的思考偏好跨重启记忆，不改启动默认或profile文件中的思考设置；日常状态右侧只显示名称与思考，容量在顶部，完整身份由F3查看；新对话沿用工作模型，恢复旧会话不会自动改模型。历史不兼容时可返回选择或按`n`明确在新对话使用。

`/configure`打开SDK/Custom分类的Provider配置弹窗，可搜索、滚动和点击；已配置项末尾显示绿色勾选。SDK选择DeepSeek、MiMo API或MiMo Token Plan后只输入API key，使用该类型默认地址；已有接入保留原地址覆盖及其他设置。保存或关闭配置后直接回原对话，不打开目录或切换模型。密钥遮蔽且旧值不回填，编辑时留空保留原认证引用；MiMo API与Token Plan凭据独立。模型选择器不提供F2配置跳转，详情按“Provider显示名 · 模型名称 · 接入协议”显示，超长尾部省略。

Custom分类的`custom`入口新增自定义接入，已有项显示用户名称。基础表单只填写接入名称、API根地址、可选API key、模型ID和协议；上下文/最大输出留空时分别显示灰色`默认256k`/`默认4k`并采用262144/4096 tokens，填写纯数字覆盖，不接受单位、符号或空格。默认是初始配置预算，不代表服务实际容量。协议默认Chat，可明确选择Responses；当前Responses思考关闭。Tab选择字段或“测试连接”“保存”，测试使用未保存草稿、不落盘密钥或研究会话，保存成功直接回对话。已有多个模型的Custom接入先选择明确编辑目标，其余参数保留。

保存、测试、使用和启动默认相互独立。SDK保存后在后台获取真实模型目录并补齐缺失模型；已有参数、默认和工作选择不覆盖，失败可从`/models`按F5明确重试。Custom草稿测试最长45秒，可取消，草稿变化使旧结果失效；不把已配置或发现成功当作测试通过。配置列表不提供旧F3高级向导，默认、可见性及高级参数通过配置文件设置。已获取目录跨重启恢复，日常选择不联网；刷新失败保留当前有效资料，地址、认证或版本变化拒绝迟到结果。活动Turn不能配置/切换，结束或Esc取消并等收尾后再操作。首次缺凭据保留问题草稿，不创建Thread。

配置文件页从`/configure`按Ctrl+O进入，提供同一文件的打开、重载、备份恢复与明确新建；Esc返回原Provider页面并保留配置草稿。表单失败保留草稿，Ctrl+R明确重载后保留修改字段并采用最新未改字段；共享接入修改会列受影响模型，下一次保存确认。

使用环境认证时，先在启动程序的进程环境中设置所选变量，例如：

```text
$env:DEEPSEEK_API_KEY='你的本地密钥'
```

托管启动优先`--profile`，其次显式启动默认，无默认时恢复最后成功工作模型及有效思考偏好；失效或无可恢复模型时提示选择，文件恢复入口提示配置默认或使用`--profile`。`config.example.json`提供具名服务与模型示例，不含密钥；模型ID和容量须按服务实际提供的值填写。支持显式`chat_completions`与`responses`协议，支持文本与函数调用；Chat可按模型设置思考，DeepSeek提供真实档位、MiMo仅启停，自定义需明确兼容声明；普通API/Custom的Responses仍关闭思考；ChatGPT账号(SIWC)可按账号实际目录使用思考模型、代码工具及持久恢复，复用本地摘要。`/configure`中的OpenAI API SDK使用普通API key、Responses和工程维护的HTTP/SSE适配器，支持代码工具及本地会话恢复；它不使用ChatGPT订阅登录。ChatGPT订阅登录由独立的`ChatGPT账号(SIWC)`入口提供，操作与验证见[SIWC人工测试](docs/guides/model-service-testing.md#chatgpt账号siwc接入)。未知自定义服务可在文件的受限`extra_body`设置不添加厂商参数、`thinking.type=disabled`或`reasoning_effort=none`；明确思考声明也通过配置文件设置。详细边界见[模型服务契约](docs/contracts/MODEL_SERVICE_CONTRACT.md)。配置默认后日常启动无需重复填写地址；托管界面使用该模型时恢复有效的思考偏好；临时选择使用`--profile <name>`。本地none认证无需API key。

```powershell
codebase-agent --repo D:\path\to\repository --profile strata
codebase-agent --profile strata
```

模型profile包含远端模型ID、协议、实际上下文窗口、输出上限/预留与压缩阈值；主推理和自动压缩使用同一运行快照。服务地址填写API根地址（例如`http://127.0.0.1:8081/v1`）；服务端窗口也须匹配配置。完整接入、测试及来回切换步骤见[人工测试流程](docs/guides/model-service-testing.md)。

托管TUI空闲时可按F4或提交`/models`（别名`/model`）打开模型列表。F4保留正在编辑的草稿；选择其他profile后保留同一Thread历史，重新建立Session，主推理与压缩一并切换。当前项配置已变化时重新选择并Enter应用，不增加二次确认；缺少凭据会显示原因。重启优先显式profile/启动默认，二者未设时恢复最后成功工作模型；文件恢复`tui --resume`入口使用`--profile`重启选择。

需要从源码直接运行而不安装时，可在本工程目录使用原有快捷命令：

```powershell
cargo cba D:\path\to\repository
```

`cargo cba <path>` 是本工程提供的本地 Cargo 别名，等价于 `cargo run -- --repo <path>`；不修改系统 `PATH`，也不需要全局安装。原始命令仍然可用。

应用默认读取固定用户级文件，Windows为`$env:LOCALAPPDATA\CodebaseAgent\config.json`。运行`codebase-agent config path`查看绝对位置；文件不存在时不会创建或改写。可以复制模板到该位置，或通过`--config <文件>`选择独立文件。不会根据启动目录或`--repo`搜索配置，也不合并多份文件。

最后成功工作模型、思考偏好与目录写入所选配置旁的`<配置文件>.model-memory.json`，可删除重建，不是第二份设置；`--config`文件各自隔离。缓存不含明文凭据，地址、类型、认证、模型身份或文件思考策略变化时旧资料不采用；改显示名保留同一稳定身份。缓存损坏或保存失败会提示，模型与配置仍可使用，失效偏好回到配置值。

文件改坏时可以在配置页或CLI明确恢复上一次有效备份：

```powershell
codebase-agent config restore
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

服务/profile的map key是稳定标识，可选`display_name`用于改展示名。SDK、Custom及ChatGPT账号的backend与认证组合见[模型服务契约](docs/contracts/MODEL_SERVICE_CONTRACT.md)；账号登录不等于普通API key认证。Windows本机API凭据保存在Credential Manager，配置只含引用；其他平台的API接入使用环境或无认证。不要把密钥正文写入JSON。缺凭据不等于配置格式无效，提交及备份规则也由该契约拥有。

每个profile使用自身容量。需要快速验收自动压缩时，显式打开调试profile（只向下收紧，不扩大模型窗口）：

```powershell
codebase-agent --repo D:\path\to\repository --debug-compact
```

调试 profile 使用 64K context window、4K 输出预留、50K 自动压缩阈值；开关只影响本次进程，省略后立即恢复正常 profile。

也可以绑定随项目提供的微型 fixture 做一次可重复的 TUI 走查：

```powershell
codebase-agent --repo tests\fixtures\repositories\rust-sample
```

安装后的可执行程序可以在目标仓库目录直接启动；不指定 `--repo` 时绑定进程当前目录：

```powershell
codebase-agent
codebase-agent --repo D:\path\to\repository
```

启动后先显示空白页；首个普通问题提交前不会创建 Thread。持久会话保存在平台应用数据目录而不是目标仓库，并按规范化 workspace 隔离。

输入 `/` 会显示按前缀筛选的本地命令候选；方向键选择，`Enter` 先填入候选，完整命令再次按 `Enter` 执行。日常只需记住：

- `/sessions`：打开当前 workspace 的会话列表，查看 History 数量和最近活动时间；方向键选择、`Enter` 切换、连续两次 `Ctrl+D` 确认删除、`Esc` 取消。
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

Agent 通过 `list_files` 查看单层目录，通过 `find_files` 递归发现路径，通过 `search_text` 和 `read_file` 收集内容证据。列表与文件发现支持有界分页。工具始终限于绑定仓库，不修改目标仓库、不执行 Shell 或编译测试。持久恢复、自动压缩及工具并行的可用入口见 [Capability Index](docs/capabilities/README.md)；产品化客户端和 Subagent 不在当前范围。完整范围见 [Mission](docs/MISSION.md)，稳定语义见 [Behavior Contract](docs/contracts/BEHAVIOR_CONTRACT.md)。
