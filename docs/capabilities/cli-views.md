# CLI Views Capability

## Capability

- **id**: `cli-views`
- **summary**: 开发构建安装、普通受管界面、按 ID 续接、会话归档与恢复及其他本机维护入口。
- **entry_points**: `scripts/package-tui.ps1` / `.sh`、`codebase-agent [tui] [--repo <root> | --resume <thread-id>]`、`thread list/archive/restore/create/show/compact`、`config path/restore`、`logs`

早期 `ask` 与 `trace` 已退役；不再提供单次无界面执行或 CLI JSONL Trace 投影。Agent、TraceRecord、RunObserver 和持久化能力继续由界面与测试消费，未来无界面入口按实际需求重新设计。

## Current behavior

### CV-004: CLI exposes only the real provider

普通启动、显式`tui`别名和按ID恢复共用受管界面。普通启动采用显式`--repo`或当前目录，恢复跨工作区定位完整ID后采用目标保存的工作区和对话；`--profile`、`--config`和`--debug-compact`共用解析及装配。两类启动均可进入模型管理与配置修复；恢复时保留已定位目标，修复后继续打开。默认配置使用固定用户数据目录，`--config`显式覆盖，不从工作区猜测配置。确定性Model只用于测试。

**Evidence**: `src/main.rs::CliArguments::parse`、`run_managed_tui`；`retired_commands_are_rejected_and_tui_is_a_managed_alias`；`tests/cli_views.rs` 的配置、模型选择及退役检查。

### CV-012: Development build installs a standalone executable

日常交付入口为根目录 `package-clew-tui.cmd` / `.command`：构建 release、打包归档与校验文件后调用本地安装器。底层 `scripts/package-tui.ps1` / `.sh` 默认只打包，显式 `-Install` / `--install` 才安装；支持跳过构建、debug 以及不安装的 stage-only 模式，Desktop sidecar 使用后者。构建失败不安装旧缓存，安装失败向上传播，保留归档供重试。安装不迁移应用数据，也不改变启动工作区规则；安装目录、旧命令遮挡与 PATH 处理以 [README主路径](../../README.md#构建并安装日常开发主入口) 为准。普通 Cargo 测试/检查不触发安装。

**Evidence**: `scripts/package-tui.ps1` / `scripts/package-tui.sh`、`scripts/install.ps1` / `scripts/install.sh`；`scripts/tests/package-tui.Tests.ps1` / `scripts/tests/package-tui.test.sh` 的隔离构建替身、staging、归档与安装调用回归（不替代原生构建/安装验证）；`tests/cli_views.rs::startup_workspace_uses_process_directory_or_explicit_relative_override` 使用不同进程目录和相对显式目录验证工作区绑定。实际平台验证范围见 [STATUS](../STATUS.md)。

### CV-007: Persistent Thread commands preserve lifecycle boundaries

`thread create --state <file> --repo <root>`显式绑定仓库；`thread show --state <file>`只读检查，`thread compact --state <file>`继续接受文件目标。`codebase-agent [tui] --resume <thread-id>`从应用数据`threads`下各工作区分区的直接根日志中定位完整ID，随后沿现有打开对话路径取得独占写权、处理不完整旧Turn，并使用保存的仓库绑定。`--repo`与`--resume`严格互斥，即使目录相同也报错；同一目标参数不能重复提供。启动目录不参与ID定位或工作区选择，日志保护范围和实际启动使用同一已解析目标。

恢复后网页工具、协作、设置/模型管理和会话切换沿用普通受管流程，`/new`和`/sessions`使用保存工作区对应的受管目录。入口不接受路径、ID前缀、外部日志导入或路径fallback，也不递归查找子对话。非法ID、未找到、歧义、损坏、失效绑定、占用和权限元数据错误明确失败，不回退到空白会话或当前目录。具体产品边界归[接口契约](../contracts/INTERFACE_CONTRACT.md#user-and-operator-views)。

**Evidence**: `src/main.rs::StartupTarget`、`CliArguments::resolve`、`run_managed_tui`；`src/conversation_catalog.rs::ConversationCatalog::find_thread`；`tests/conversation_catalog.rs`的`thread_lookup_*`；`tests/cli_views.rs::resume_complete_id_from_another_directory_uses_the_managed_thread`、`resume_requires_an_exact_id_and_does_not_search_subdirectories_or_cwd`、`resume_rejects_an_id_present_in_multiple_workspaces`；`src/model_runtime.rs::resume_without_model_retains_target_until_selection_restores_the_same_thread`、`resume_rejects_missing_permission_metadata_and_child_threads_with_or_without_model`；`src/tui.rs::recovery_events_are_visible_before_new_turn_events`。本轮具体验证结果与安装状态归[STATUS](../STATUS.md)。

### CV-013: Managed-root conversations can be listed, archived and restored

- `codebase-agent thread list --repo <root>` 返回该已存在工作区中的活动会话清单；加 `--archived` 则只返回已归档。清单输出固定 JSON（工作区根、筛选状态，以及有效 ID / 标题 / 可检查状态），不输出模型历史、配置或凭据。 尚未有受管会话的工作区返回空表、不新建存储分区。TUI `/sessions` 仍走活动目录，没有另造归档界面。
- `codebase-agent thread archive --id <id>` 和 `thread restore --id <id>` 只接受受管根会话的完整 ID，自动使用该会话原有的工作区绑定；不支持交给维护入口任意路径。动作不会新建会话、移动聊天日志、改变权限或中止其他进程；有写者则拒绝，无写者时重复同一操作幂等。
- 直接 `--resume <id>` 与 `app-server --stdio --resume <id>` 均拒绝已归档会话，并提示显式恢复。TUI 也不能用过期列表绕过：取得日志写锁后、打开可写句柄或修复前再次检查归档状态。恢复后原 ID、历史和权限继续使用。只读 `thread show --state <file>` 仍可检查，不将归档当作恢复。

**归档证据**：`tests/app_server_stdio.rs::archived_managed_id_is_hidden_and_never_resumes_until_explicit_restore`，真实子进程、并发写锁、隔离本机假模型及原历史字节核对；[独立原生 TUI/stdio 验收](../archive/plans/session-lifecycle-plan.md#共享阶段验收记录)不需要真实凭据。

### CV-008: Explicit checkpoint commands accept operator-provided summaries

`thread compact --state <file> --summary-file <summary.md>` 使用操作者提供的非空摘要，取得 store 写权，输出覆盖序号和摘要字节数；随后 `thread show` 报告投影后的 History 数，不展示摘要正文。

**Evidence**: `src/main.rs::run_thread_command`；`tests/cli_views.rs::thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary`。

## Impact Surface

参数与装配变化检查 CV-004/007，会话归档与 checkpoint 检查 CV-007/008/013，构建安装与跨目录启动检查 CV-012。诊断事件、隐私和生命周期仍由 [Agent runtime](agent-runtime.md) 与 [TUI](tui-conversation.md) 承载。原 CV-001/002/003/005/006 的 CLI 输出投影随命令退役，不以测试专用死代码维持旧入口。
