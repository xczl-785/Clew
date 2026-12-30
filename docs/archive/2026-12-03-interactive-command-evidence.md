# Agent 命令交互：管道验证与暂缓决定

这是 2026-12-03 的方案与实测摘要，不是现行功能、开发计划或再次开工的授权。只保留材料，不移入旧分支的测试或其他改动。现行能力见[受限命令](../../capabilities/restricted-commands.md)，重开条件见 [Deferred 的「权限、命令与编辑候选」](../DEFERRED.md#权限命令与编辑候选)。

## 验证想回答什么

脚手架或测试程序启动后，有时需要根据实际提示补送普通任务数据并继续同一个进程。问题不是能否打开一个终端，而是当前非交互命令能否得到同一结果，以及若不能，普通 stdin 管道是否足够。用户手动使用的右侧终端、MCP 的受管标准流、Agent 的 `run_command` 是各自独立的入口，不能相互替代或转授权限。

| 历史实测 | 观察与结论 |
| --- | --- |
| macOS Seatbelt，固定数据夹具 | 普通 `Execution` 的 stdin 不开放，夹具立即观察到 EOF 并退出 0。受限 `StdioExecution` 使用普通管道而非 PTY，可先读到 ready，再依次送两份数据、分别收到对应回执。关闭输入写端后观察到 EOF；另做 Stop 与由夹具计时触发的停止，均确认原进程组回收。 |
| macOS Seatbelt，真实 [npm 11.12.1 的内置初始化器](https://github.com/npm/cli/blob/v11.12.1/lib/commands/init.js) | Node 26.0.0、`init-package-json` 8.2.5；使用独立空项目、空用户／全局配置及默认模板，无网络、安装或项目脚本。管道路径按提示输入普通元数据，先给无效版本，确认 npm 重问，改为 `0.2.0` 后生成 manifest。提示途中停止则不生成文件，原进程组确认回收。普通受限执行直接运行交互初始化，没有输入，在第一个提示后以 1 退出，未生成文件。 |
| npm 非交互对照 | 在独立空项目使用 `npm init --yes` 再用 `npm pkg set` 写相同的名称、版本、描述及关键词。两步均退出 0；解析后的整个 `package.json` 与管道样本相等，不只是个别字段相同。 |

历史测试证明了受限管道的机械可行性和一个固定工具的行为；计时停止由夹具触发，不是产品的交互超时验收。没有接入 Agent 工具，没有验证 PTY、Windows、Linux 或真实 Agent 循环，也不把此结果推广到任意初始化器、脚本、插件或配置。本次归档只核对原记录，没有重跑这些实验。

## 留下的取舍

- **该案例不用做功能。** 有命令参数能得到同一结果时，使用现有非交互工具。待 [Deferred](../DEFERRED.md#权限命令与编辑候选) 所述真实需求出现，再用一个确实无法非交互等价、且可证明输入作用的任务验证。先区分普通管道和必须依赖真实终端的行为，不把通用 PTY 当作前置条件。
- **若管道已足够，沿现有进程生命周期开最窄的入口。** 原宿主继续持有进程。启动时明确开启输入，续写绑定同一 Thread／Session、进程实例和现行权限；写、关闭输入和 Stop 的先后有据。回执区分输入已接纳、实际写入、程序已响应；EOF 不等于退出，Stop 不等于回收。输入或结果不确定时不自动重发，恢复历史不复活句柄。
- **不由输入扩大授权。** 只为已证实的普通任务数据设计，不用进程提示、旧启动批准或 Full Access 替代新动作应有的权限判断。不处理账号／凭据、交互式破坏性确认，不接管用户终端。程序、版本、启动参数、配置或插件会改变输入含义时，应在对应场景重新证明边界。

原研究参考的是 Codex 固定提交 `89461ea6833832b0551ce24ee32205824d5c108d` 的[进程管理](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/core/src/unified_exec/process_manager.rs#L895-L1037)和[客户端命令协议](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/app-server-protocol/src/protocol/v2/command_exec.rs)：借鉴进程身份和生命周期，以及普通流、PTY、写入、关闭输入各自独立的表达方式。客户端协议不是 Clew Agent 的权限来源，未移植代码。

## 原记录身份

- 旧分支 `feature/cba-interactive-command`，研究基线 `e4358d8bc0a76f6a2dc6c27004f629056f3c8ecc`。
- `98f633688c6511a9fa1d93b08456b241d084bedd`：旧版 `CodebaseAgent/crates/restricted-execution-seatbelt/tests/execution.rs` 内的 `restricted_stdio_pipe_feedback_eof_and_reclamation`，及初版方案。
- `47809cb6b77fe3ee635f17f8a32dd71f39335d54`：在旧版 `CodebaseAgent/docs/practice/cba-interactive-command-plan.md` 记录真实 npm 和非交互对照，明确未进入 Agent 接线阶段。旧路径、测试和工作区不是当前主线依赖。
