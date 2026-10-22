# CLI Views Capability

## Capability

- **id**: `cli-views`
- **summary**: 开发构建安装、普通受管界面、文件恢复与 Thread/配置/日志维护入口。
- **entry_points**: `scripts/dev-install.ps1` / `.sh`、`codebase-agent [tui]`、`tui --resume`、`thread create/show/compact`、`config path/restore`、`logs`

早期 `ask` 与 `trace` 已退役；不再提供单次无界面执行或 CLI JSONL Trace 投影。Agent、TraceRecord、RunObserver 和持久化能力继续由界面与测试消费，未来无界面入口按实际需求重新设计。

## Current behavior

### CV-004: CLI exposes only the real provider

普通启动和显式 `tui` 别名共用受管界面，显式 `--repo` 优先，否则使用当前目录；`--profile`、`--config` 和 `--debug-compact` 共用解析及装配。普通入口可进入模型管理与配置修复；文件恢复要求有效模型配置。默认配置使用固定用户数据目录，`--config` 显式覆盖，不从工作区猜测配置。确定性 Model 只用于测试。

**Evidence**: `src/main.rs::CliArguments::parse`、`run_managed_tui`；`retired_commands_are_rejected_and_tui_is_a_managed_alias`；`tests/cli_views.rs` 的配置、模型选择及退役检查。

### CV-012: Development build installs a standalone executable

日常构建入口为 `scripts/dev-install.ps1` / `scripts/dev-install.sh`，构建成功后安装到用户级根目录的 `bin`；支持独立安装已有产物及debug/release选择。构建失败不安装旧缓存，替换失败保留原安装程序。安装不迁移应用数据，也不改变启动工作区规则；具体命令与PATH处理以 [README主路径](../../README.md#构建并安装日常开发主入口) 为准。普通Cargo测试/检查不触发安装。

**Evidence**: `scripts/dev-install.ps1` / `scripts/dev-install.sh`；`scripts/tests/dev-install.Tests.ps1` / `scripts/tests/dev-install.test.sh` 的隔离安装回归；`tests/cli_views.rs::startup_workspace_uses_process_directory_or_explicit_relative_override` 使用不同进程目录和相对显式目录验证工作区绑定。实际平台验证范围见 [STATUS](../STATUS.md)。

### CV-007: Persistent Thread commands preserve lifecycle boundaries

`thread create --state <file> --repo <root>` 显式绑定仓库；`thread show --state <file>` 只读检查。`tui --resume <file>` 取得独占写权，修复不完整旧 Turn，使用文件保存的仓库并建立新 Session。`--repo` 与 `--resume` 互斥；顶层 `--resume` 不开放，普通界面通过 `/sessions` 选择当前工作区会话。文件入口保留既有非受管交互语义，完整恢复功能另行整理。

**Evidence**: `src/main.rs::run`、`run_thread_command`；`file_resume_keeps_saved_binding_and_rejects_conflicting_or_missing_paths`、`resumed_logging_scope_uses_persisted_repository`；`tests/cli_views.rs::thread_create_show_and_resume_use_the_persisted_binding`；`src/tui.rs::recovery_events_are_visible_before_new_turn_events`。

### CV-008: Explicit checkpoint commands accept operator-provided summaries

`thread compact --state <file> --summary-file <summary.md>` 使用操作者提供的非空摘要，取得 store 写权，输出覆盖序号和摘要字节数；随后 `thread show` 报告投影后的 History 数，不展示摘要正文。

**Evidence**: `src/main.rs::run_thread_command`；`tests/cli_views.rs::thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary`。

## Impact Surface

参数与装配变化检查 CV-004/007，Thread 与 checkpoint 检查 CV-007/008，构建安装与跨目录启动检查 CV-012。诊断事件、隐私和生命周期仍由 [Agent runtime](agent-runtime.md) 与 [TUI](tui-conversation.md) 承载。原 CV-001/002/003/005/006 的 CLI 输出投影随命令退役，不以测试专用死代码维持旧入口。
