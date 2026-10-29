# run_command 试用反馈定位（2026-10-29）

后续用户已批准分层修复，实施及新验证归[兼容修复记录](2026-10-29-command-compatibility-fix.md)。下文保留定位阶段的基线、原始复现和当时未修改实现的事实，不作为当前修复进度。

用户要求先定位，不修改实现。CBA 基线为 `8878490`；Codex 对照为本机只读源码 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`，不是对上游最新版本的声明。Codex 仅静态阅读，未构建或运行；CBA 问题使用已安装 helper 和自有 local 夹具复现。测试清单见[试用清单](../guides/permission-command-checklist.md)。

## 1. 工作目录路径兼容：已复现

CBA `src/permissions.rs::resolve_cwd` 调用 `std::fs::canonicalize`，Windows 返回扩展长度路径。`src/tools/run_command.rs::request/path_text` 原样变成请求 cwd；模块 `src/helper_backend.rs` 将其原样传给 native working_directory。

实测在普通绝对 cwd 下，`(Get-Location).Path` 拼接后 `.NET File.WriteAllText` 成功；使用同目录的 `\\?\` cwd 时，PowerShell 返回 `Microsoft.PowerShell.Core\FileSystem::\\?\D:\...`，拼接后传给 .NET 报路径语法错误。已在普通子进程和真实 MXC 子进程分别复现；后者退出 1 且资源回收确认。这定位到命令环境的路径表示兼容，不能当作 MXC 写权限拒绝。

Codex 有对应宿主处理：`codex-rs/utils/path-utils/src/lib.rs::normalize_for_native_workdir` 在 Windows 使用 `dunce::simplified`；`path_utils_tests.rs::windows_verbatim_paths_are_simplified` 明确测试扩展前缀到普通路径。app-server 的 request_processors/thread_processor 使用该函数；`utils/absolute-path/src/lib.rs` 的规范化使用 `dunce::canonicalize`。这些证据证明 Codex 有兼容层，不代表所有路径/入口都会无条件去前缀。

待后续修复设计：区分权限判定的规范路径与交给 shell 的兼容工作目录，不应全局字符串裁剪前缀、牺牲长路径/UNC/别名安全，也不应仅靠提示让模型承担宿主兼容责任。

## 2. 中文错误编码：已复现

CBA 命令原样传入 Windows PowerShell，无输出编码初始化；`src/restricted_execution.rs::outcome` 对两条原始字节流直接使用 `String::from_utf8_lossy`。

通过同一已安装 helper，显式环境按工具允许列表构造，主动执行 `[Console]::Error.WriteLine('中文错误'); throw '中文异常'`：默认 stderr 的“中文”字节为 `D6 D0 CE C4`，并非 UTF-8，被当前适配层解码为乱码。增加 `[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)` 后，“中文”字节为 `E4 B8 AD E6 96 87`，中文错误和 throw 异常均清晰；两次均真实退出 1、回收确认。

普通宿主子进程对照默认即输出 UTF-8，说明不能用外部终端的一次成功代替真实 MXC 进程环境验证。

Codex `codex-rs/shell-command/src/powershell.rs::prefix_powershell_script_with_utf8` 在脚本前插入 `try { [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 } catch {}`；`core/src/tools/runtimes/unified_exec.rs` 的 PowerShell 分支实际调用它。CBA 缺少这一宿主命令准备步骤。

兼容注意：该 Codex helper 的已识别 flag 列表未包含 CBA 使用的 `-NonInteractive`，不能直接复制调用便宣称生效；原生子程序的自选编码、管道输入编码、文件编码也不是这一个设置全部解决的范围。当前仅定位，未加入生产初始化或解码改动。

## 3. 失败分类：现有字段未证明误分类，说明存在缺口

`outcome` 仅在 `ExecutionFact::NotStarted` 的 InvalidRequest、BackendUnavailable、UnsupportedPolicy 分支填写 `rejection`；进程真实退出时报告 `root_exited` 和退出码，rejection 为 null。用户所见 exit 1 / rejection null，不能据此称为沙箱拒绝。

反方向也不成立：进程已经启动后，写入受保护文件被 OS/MXC 拦截，进程仍可能以 1 退出而没有结构化 rejection；程序甚至可能捕获错误后返回 0。因此 rejection null 不是“沙箱从未拦截”的证明。需要错误内容、已知策略和前后文件事实共同判断。

Codex `core/src/unified_exec/process.rs::check_for_sandbox_denial_with_text` 同时考虑执行器明确报告与 `sandboxing/src/denial.rs::is_likely_sandbox_denied`；后者明确承认启发式，结合非零退出及 permission denied/read-only file system 等关键词，不能保证因果归因。CBA 目前不做这一文本推测。后续可以改善原因的可读说明，但不能把猜测改写为确定的结构化事实，也不需提前引入审批。

## 截图中的 Git 失败

只读检查 `git -C D:/Program/CGraph-main rev-parse --show-toplevel` 在当前宿主环境也返回“不是 Git 仓库”。本次信息不足以归因于沙箱；该目录当前不被 Git 识别为仓库。未改动该目录。

## 证据与范围

临时探针通过模块公开 Execution 接口，使用真实安装 helper，模拟工具 argv/环境并记录原始 stderr 字节；不是完整模型会话录制。源码链路另行核对。探针及 JSONL 保存在忽略目录 `local/command-feedback-probe/`，仅本机可用；关键复现结果已写在本文，文档使用不依赖该目录存在。生产源码、构建配置和安装程序均未修改。

结论：前两项为已定位的宿主兼容缺口；第三项应保留事实分类并改善解释，不应把所有非零退出统一改为沙箱拒绝。修复尚未启动。
