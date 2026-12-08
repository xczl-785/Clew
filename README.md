# Clew

Clew 是一个面向任意本地代码库、用于个人本地日常开发的通用编码 Agent。核心 Agent Harness 使用 Rust 实现，**Clew Desktop（Electron/React）与 TUI 不分主副，同为本地 Rust `app-server` 控制面的表现层**，共享配置、凭据、会话历史、工具执行域与权限语义。

## 安装与更新（TUI / Desktop 分离分发）

**安装或更新 Clew TUI**（无需 Rust 环境，重复执行即可更新到最新版本）：

Windows PowerShell：

```powershell
irm https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.ps1 | iex
```

macOS：

```bash
curl -fsSL https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.sh | bash
```

本地从源码打包独立 TUI 压缩包（产物输出至 `dist/`，可用 `scripts/install.ps1 -Archive <zip>` 离线安装）：
- Windows：双击 [package-clew-tui.cmd](package-clew-tui.cmd) 或运行 `powershell -File scripts/package-tui.ps1 -AlsoLatestAlias`
- macOS：运行 [package-clew-tui.command](package-clew-tui.command) 或 `bash scripts/package-tui.sh --also-latest-alias`

本地打包 **Clew Desktop** 桌面端安装包：
- Windows：双击 [package-clew-desktop.cmd](package-clew-desktop.cmd)（产物位于 `desktop/release/`）
- macOS：运行 [package-clew-desktop.command](package-clew-desktop.command)（产物位于 `desktop/release/`）

它在绑定工作区内理解代码、修改文件、执行适当检查并解释结果；分析或问答按用户要求完成，明确要求暂不修改时遵守该范围。工具调用受宿主权限约束，并保留可审计的执行事实。长期只面向个人本地使用，不建设服务端或云端多租户。

## 当前状态

当前阶段、是否存在活动切片及重新进入实践的条件见 [Current Status](docs/STATUS.md)。

## 从哪里开始

- 使用桌面应用（独立于 CLI）：参见 [Clew Desktop 构建与使用](desktop/README.md)，覆盖可用能力和未接入项见 [桌面能力](docs/capabilities/desktop-local.md)。
- 第一次了解项目：继续阅读 [Mission](docs/MISSION.md)，再查看 [Current Status](docs/STATUS.md)。
- Agent 或自动化工具准备工作：先遵守 [AGENTS.md](AGENTS.md)，由它按任务路由所需文档。
- 日常开发、安装更新与启动：使用下方[构建并安装](#构建并安装日常开发主入口)。
- 查找某份文档的职责：[Documentation Guide](docs/README.md)。
- 查看当前已实现能力及其验证入口：[Capability Index](docs/capabilities/README.md)。
- 搜索公开资料和阅读网页：使用[网页检索工具](docs/capabilities/web-retrieval.md)，需宿主network=allow。完整正文仅在Session内存，重开或淘汰后引用失效；摘录与来源仍保存在对话中。
- 使用多文件补丁、查看Turn差异：[编辑能力](docs/capabilities/coding-edits.md)；真实模型体验见[编码检查指南](docs/guides/coding-edits-testing.md)。
- 调整默认编码指引：[系统提示词](src/prompts/coding.md)；与压缩提示词一样编译时嵌入，修改后需重新构建安装。任务范围与交付要求见[默认编码行为契约](docs/contracts/BEHAVIOR_CONTRACT.md#default-coding-behavior)。
- 使用全局与项目规则：支持 Clew 用户目录规则、项目祖先目录链和`AGENTS.override.md`；来源、预算、作用域与生效时机见[项目规则契约](docs/contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)。
- 在输入中指定文件或目录：键入`@`及路径片段，上／下选择、Tab或Enter确认；选中后插入可编辑的相对路径文字，不自动附加文件正文。运行中可使用已取得候选缓存，新扫描在Turn空闲时执行；完整边界见[文件路径引用](docs/contracts/FILE_REFERENCES_CONTRACT.md)，实现与回归入口见[TUI能力](docs/capabilities/tui-conversation.md#文件路径引用)。
- 切换界面语言、维护翻译或新增语言：[国际化](docs/capabilities/internationalization.md)。
- 复跑超大历史恢复与绘制测量：[TUI 性能基准](docs/guides/tui-performance.md)。
- 定位本地日志、开启定向 DEBUG、查询退出健康摘要：[日志使用](docs/guides/LOGGING.md)。
- 定位配置、状态和缓存，使用搬移/重置脚本：[本地数据与维护](docs/guides/local-data.md)。
- 查看测试用微型代码库：[Fixture Repositories](tests/fixtures/repositories/README.md)。
- 追溯阶段总结、旧计划与验收记录：[Archive](docs/archive/README.md)。

README 只提供项目入口，不维护一份与 `AGENTS.md` 竞争的强制阅读顺序。

Windows 构建安装同时部署 MXC helper 到 `bin/mxc/0.1.0/`，附带来源和许可材料；源码位于本工程 [crates/restricted-execution-mxc](crates/restricted-execution-mxc/README.md)，不再需要兄弟工程目录。Windows应用会话的 `run_command` 按宿主权限在 MXC 中执行，默认工作区可写、网络禁止；原仓库读取工具仍保持只读过滤。配置和限制见[权限执行契约](docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，维护与复验入口见[模块接入说明](crates/restricted-execution-mxc/docs/clew-integration.md)。

## 目录职责

```text
Clew/
├─ AGENTS.md
├─ README.md
├─ Cargo.toml
├─ desktop/                # Electron/React 桌面端表现层及匹配 sidecar 的装配
├─ scripts/                # 开发构建、安装更新与脚本回归
├─ docs/
│  ├─ README.md
│  ├─ MISSION.md
│  ├─ STATUS.md
│  ├─ DEFERRED.md
│  ├─ contracts/            # 行为契约总入口与领域规则
│  ├─ architecture/         # 系统总览与模型/交互详细设计
│  ├─ guides/               # 接入、操作与日志排障指南
│  ├─ capabilities/         # 已实现能力及回归入口
│  ├─ research/             # 仍有参考价值的外部调研与架构评估
│  └─ archive/              # 保留用于回溯实现决策与收口边界的历史记录
├─ crates/responses-protocol/ # 独立 Responses 流校验库
├─ crates/coding-patch/      # 固定版本复用的补丁引擎与Turn差异算法
├─ crates/restricted-execution-mxc/ # Windows MXC 请求、受管执行与 helper
├─ crates/restricted-execution-seatbelt/ # 固定Codex来源的Mac策略与进程执行
├─ src/
│  ├─ lib.rs
│  ├─ agent/          Turn、Step 和模型—工具循环
│  ├─ repository/     Repository Binding、路径与受控读写访问
│  ├─ model/          Model 契约与真实模型适配
│  ├─ tools/          ToolSpec、Registry、读取/编辑及受限命令工具
│  ├─ history/        Session 运行态对话事实与 Call/Output
│  ├─ thread_store.rs 持久 Thread JSONL 与恢复投影
│  ├─ conversation_catalog.rs 托管会话目录
│  ├─ main.rs         组合入口、CLI 参数与命令投影
│  └─ tui.rs          本地观测交互面
└─ tests/
   ├─ support/        测试专用确定性 Model 替身
   └─ fixtures/repositories/
      ├─ README.md
      ├─ rust-sample/
      └─ cpp-sample/
```

这些目录表达责任边界，不代表必须立即为每个目录创建复杂抽象或独立 crate。

## 当前使用方式

下方相对脚本路径以`Clew/`工程目录为基准；从AgentLab顶层先运行`cd .\Clew`。脚本也可以通过完整路径从任何目录调用。安装后的程序可在目标目录直接启动；`--repo`指定工作区，不改变用户级应用配置位置。

当前保留两条主要路径：离线确定性验证用于检查 Harness 行为，托管 TUI 用于绑定真实仓库进行交互和压力测试。普通启动与显式 `tui` 共用受管界面；早期 `ask`、`trace` 已退役。需要按ID恢复对话、Thread文件检查或显式checkpoint时，从[CLI Views Capability](docs/capabilities/cli-views.md)查找相应操作入口。

桌面可在「设置 → 工作区与目录 → 全局 AGENTS.md」保存本机全局规则；已有会话下一轮读取，不改变正在运行的一轮。

规则按“CBA全局 → 项目根到有效工作目录”的顺序加载。全局目录默认为用户主目录下的`~/.clew`；项目默认从绑定工作区根向上寻找最近的`.git`标记，没有标记时只检查绑定根。每目录优先`AGENTS.override.md`，其次`AGENTS.md`；项目空override不会再加载同目录默认文件，全局空override则可回退。发现上层规则不扩大工作区写权限，某条Shell命令的`cwd`或`cd`也不改变会话规则范围。

用户级配置可通过 `project_instructions.root_markers` 定义项目规则发现根标记（默认 `[".git"]`，显式列表替换默认，空列表只检查绑定工作区根），通过 `project_instructions.fallback_filenames` 定义标准规则文件之后的备用名称（默认空）。每目录只选 `AGENTS.override.md`、`AGENTS.md`、备用列表中的首个普通文件，空文件也遮蔽后续候选；全局规则仍只使用两种标准名。名称只允许简单文件名，配置错误明确失败；发现根不扩大工具权限。示例见 [config.example.json](config.example.json)，完整边界见[项目规则契约](docs/contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)。新Session捕获当前配置，子Agent继承父方已应用的发现策略。

规则以Session快照作为独立user角色上下文发送，不混入基础系统提示或持久对话历史。已有Session不热更新；新建、重新打开、恢复或切换模型重建Session后读取新版，子Agent继承父方已应用的全局快照并重新加载项目规则。项目规则共享32 KiB读取预算，未完整加载的来源会在主会话启动提示、子方创建/恢复工具结果及模型上下文中标明；全局规则独立限32 KiB，超限或读取/文本错误明确报错。有效工作目录以下不全仓扫描，修改更深目录前仍需模型按路径查阅适用规则。

在输入框输入 `$`（或 `/skills`）打开 Skill 候选，继续输入筛选，↑↓ 选择，Enter/Tab 插入；此时不会发送消息，继续写需求后再次 Enter 提交。选中引用整体编辑、删除，并携带具体包身份；Esc 关闭候选并保留文字。`/skills manage`（候选中 Ctrl+G）管理启用/禁用：空格切换、Enter 插入、R 刷新。`/skills refresh` 仍可显式刷新。选择不表示正文已读取；未知、歧义、失效或禁用的显式要求会保留草稿并提示修正，实际加载由运行时复验。

默认发现用户 `~/.agents/skills`、应用根 `~/.clew/skills`，以及从发现目录向上至绑定仓库根之间各级 `.agents/skills`。应用配置中的 `skills.extra_roots` 可添加绝对目录，`skills.disabled` 保存禁用的绝对 `SKILL.md` 身份路径，示例见 [config.example.json](config.example.json)。Thread 保存发现目录，恢复时沿原目录复验；读取 Skill 不授予写入、Shell 或安装能力。

可在 Skill 包内手工创建或更新 `agents/openai.yaml`，为候选提供友好名称和短描述，然后执行 `/skills refresh`：

```yaml
interface:
  display_name: "架构分析"
  short_description: "检查职责边界和依赖方向"
```

两个字段缺失或为空时回退到 `SKILL.md` 的名称和描述；分别最多 128/512 个字符，类型错误等问题进入发现诊断。候选支持搜索显示名和真实名称，插入的仍是真实 `$name`。图标、默认提示、工具依赖等字段尚未接入，程序不会自动安装依赖或回写文件。

### 构建并安装（日常开发主入口）

首次安装和每次修改后的日常开发构建，统一运行以下脚本。**脚本编译成功后自动更新本机安装程序，不需要再手工复制。** 这是开发期快速安装/更新工具，正式分发的安装体系以后另定。机器需要 Rust/Cargo 及宿主构建工具（Windows MSVC 工具链需要对应 C++ Build Tools）。

Windows PowerShell：

```powershell
.\scripts\dev-install.ps1
```

MXC crate 与应用共享本工程 `Cargo.lock`，但应用和 helper 必须通过两次 Cargo 调用构建：应用不启用 `helper-backend`，helper 单独启用。不能用一次 `--workspace --all-features` 构建代替，否则 Cargo feature 统一会把 SDK 带入应用构建。安装脚本负责这个顺序；无需再维护第二套源码或模块锁文件。

macOS/Linux（需要 Bash）：

```bash
bash scripts/dev-install.sh
```

Mac命令后端使用从Codex固定版本提取的Seatbelt实现，策略随程序嵌入，调用系统`/usr/bin/sandbox-exec`，无需安装MXC或Codex。命令使用非交互`/bin/sh -c`；权限与清理平台差异见[受限命令](docs/capabilities/restricted-commands.md)。Unix安装会同时附带Mac模块的许可与来源材料。Linux尚无受限命令后端。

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
clew
clew --repo ..\another-repository
```

从用户主目录（`~`）或磁盘根目录启动时，请显式指定项目，例如 `clew --repo "/path/to/project"`，或先 `cd` 到项目再启动。工作区不能包含应用自身的数据目录`~/.clew`，因此不能直接把整个主目录当作工作区。程序会说明冲突及选择项目的方法。

普通启动未指定 `--repo` 时使用启动时的当前目录；相对 `--repo` 也从该目录解析，不自动向上查找 Git 根目录。安装位置与源码位置不参与工作区选择。`clew --resume <thread-id>` 与 `clew tui --resume <thread-id>` 同义，按完整对话ID跨工作区查找受管根对话，并使用该对话保存的工作区。`--repo` 与 `--resume` 严格互斥，即使目标目录相同也不能同时提供；重复提供任一目标参数同样报错。

`--resume`从应用数据`threads`下各工作区分区的直接根日志中定位ID，不递归查找子对话，不接受日志路径、ID前缀或外部文件导入。ID非法、找不到、重复匹配或目标不可恢复时明确报错，不回退到路径、当前目录或新对话。恢复后共用普通受管界面、模型管理、配置修复、网页工具和协作能力；模型配置问题保留恢复目标，修复后继续打开该对话。`/sessions`列出恢复工作区对应的受管会话。`thread create/show/compact --state <file>`仍是按文件操作的维护命令，不随`--resume`改成ID参数。

脚本提供 Windows 与 Unix 两套入口；非 Windows 的受保护凭据与账号登录仍有应用平台限制，不因提供安装脚本而承诺功能完全一致。

### 离线确定性验证

Harness 的正常、失败、预算和工具循环回归使用 `tests/support/` 中的确定性 Model 替身和 fixture repository。该替身不从产品库导出，也不是 CLI Provider：

```powershell
cargo test
```

Windows 的受保护凭据及符号链接验证依赖宿主权限，默认明确忽略，不算通过。具备相应权限时可单独运行（不会使用真实凭据）：

```powershell
cargo test --offline --bin clew credentials::tests::protected_store_roundtrip_uses_only_a_new_fake_credential -- --ignored --exact
cargo test --offline --bin clew config_store::tests::repository_aliases_and_auxiliary_symlinks_cannot_bypass_write_guard -- --ignored --exact
cargo test --offline --test repository_binding allows_internal_symlinks_and_rejects_external_symlinks -- --ignored --exact
```

上下文扩展项另提供两个显式线上诊断入口：`cargo run --example model_token_calibration` 比较估算与 Provider usage，`cargo run --example model_compaction_quality` 用纯虚构数据检查摘要事实保留。两者使用通用配置模型，默认测试和日常启动不会运行它们；规模恢复回归可离线运行 `cargo test --test history_display_scale`。

诊断示例独立于应用配置：运行前设置`MODEL_ID`与`MODEL_BASE_URL`；认证可选`MODEL_API_KEY`，协议可选`MODEL_PROTOCOL`，关闭思考等服务参数可用JSON格式的`MODEL_EXTRA_BODY`。它们只读取进程环境，不加载环境文件。

### 托管 TUI

安装后在目标代码库目录运行 `clew`，或显式指定目标与模型：

```powershell
clew --repo D:\path\to\repository --profile strata
```

首次使用，输入 `/configure` 配置接入，再输入 `/models` 选择模型与可用思考选项。普通 API key 与 ChatGPT 订阅账号使用各自的接入入口。接入、测试、选择及会话内来回切换步骤见[模型服务操作与测试指南](docs/guides/model-service-testing.md)；配置字段、凭据和启动选择顺序见[模型服务契约](docs/contracts/MODEL_SERVICE_CONTRACT.md)。密钥不写入配置 JSON。

应用使用固定用户级配置，不从目标仓库搜索。`clew config path` 显示文件位置，`--config <文件>` 选择独立配置，`clew config restore` 明确恢复有效备份；模板见 [config.example.json](config.example.json)。工具并行和 Subagent 数量等限制也在同一配置中维护，取值与生效时机分别见[工具调度规则](docs/contracts/INTERFACE_CONTRACT.md#managed-tui-conversation-shell)及[Subagent 指南](docs/guides/subagent-testing.md)。

日常操作：

| 任务 | 操作 |
| --- | --- |
| 提问或补充当前执行 | Enter；运行中为 Steer，Tab 排到下一轮，Ctrl+J / Shift+Enter 换行 |
| 取消与取回未发送输入 | Esc 请求取消并等待收尾；空闲时 Ctrl+U 取回保留项。Queue 与未确认 Steer 的取消处理不同，见[输入交付规则](docs/capabilities/tui-conversation.md#cv-011-queuesteer-client-projection-and-serial-delivery) |
| 阅读对话与工作过程 | PageUp / PageDown，Ctrl+Home / Ctrl+End；鼠标点击工作组或工具摘要展开/收起，工具详情独立展开 |
| 权限选择与审批 | `/permissions`选择当前/待开始对话权限；人工申请可按d查看完整详情，Auto审查在工具节点显示，见[权限指南](docs/guides/permission-approval.md) |
| 管理会话 | `/sessions` 搜索与选择，Enter 打开，Ctrl+R 改名，连续两次 Ctrl+D 确认删除；`/new` 进入空白会话 |
| 查看运行与诊断 | 主对话查看工作过程与工具详情，主界面保留模型和容量；日志入口见[日志指南](docs/guides/LOGGING.md) |
| 选择与剪贴板 | 鼠标拖选、双击词、三击逻辑行；有选区时 Ctrl+C / Ctrl+Insert / 右键复制纯文本（Windows）；无选区时右键粘贴到当前可编辑的对话输入框，不自动发送，见[选择规则](docs/capabilities/tui-conversation.md#选择与纯文本复制) |
| 退出 | 空闲时 Ctrl+Q；无选区时 Ctrl+C 退出，未完成 Turn 下次按中断恢复 |

新会话首个成功回合后，后台使用当前模型尝试生成一次会话标题，最多增加一次请求；失败保留本地标题，不阻塞对话。手动改名优先，清空标题恢复本地默认且不再自动生成。已完成回合的旧会话不批量补生成。

工作过程展示模型实际给出的过程回复和工具活动，最终回答独立显示。正文不设常驻顶栏；输入框上方左侧显示项目短名，右侧集中模型、思考策略与已测量的上下文容量。终端标签页显示项目短名与会话名，未命名时使用Clew。恢复会话可阅读旧消息和按需展开的历史工具详情，但可阅读的内容不等于当前模型上下文；checkpoint 摘要正文不在对话中展示。完整呈现与恢复边界见[对话能力](docs/capabilities/tui-conversation.md)。

从源码直接运行可使用 `cargo cba <repository-path>`，等价于 `cargo run -- --repo <repository-path>`，不安装程序。快速验收自动压缩时加 `--debug-compact`，只向下收紧本进程预算；参数规则见[托管运行能力](docs/capabilities/tui-conversation.md#cv-010-managed-conversations-remain-outside-the-workspace)。

## 边界与进一步阅读

Agent 通过 `list_files` 查看单层目录，通过 `find_files` 递归发现路径，通过 `search_text` 和 `read_file` 收集内容证据。这些仓库工具保持只读、根目录限制与有界分页；Windows 的 `run_command` 则按宿主权限在 MXC 中执行，不能把旧仓库工具边界套用到命令入口。持久恢复、自动压缩及工具并行的可用入口见 [Capability Index](docs/capabilities/README.md)；直接子方协作、结果回流和显式恢复已提供，`/agents`、`Ctrl+G`或底部协作摘要可只读查看子方状态与完整对话，操作与边界见 [Subagent 指南](docs/guides/subagent-testing.md)。界面派工、多窗口及后台生命周期等未开放范围见 [DEFERRED](docs/DEFERRED.md)。完整范围见 [Mission](docs/MISSION.md)，稳定语义见 [Behavior Contract](docs/contracts/BEHAVIOR_CONTRACT.md)。
