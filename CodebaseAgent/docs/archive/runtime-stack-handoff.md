# 运行时栈配置修复交接

交接日期：2026-11-02。本文保留普通对话栈溢出修复前的诊断、授权边界和交接快照；以下各节描述交接当时的状态，不再作为待实施指令。后续修复、安装和验证结果见[修复记录](2026-11-02-runtime-stack-fix.md)，项目当前动作与未验收事项由 [STATUS](../STATUS.md) 管理。原始转储和日志仍须保留。

## 目标、授权和边界

目标：为 CBA 明确合适的运行时栈预算，消除已报告的普通对话主线程栈溢出，并用实际可执行文件的运行证据验证；向用户解释修复机制和验证限制。

用户认可的方向是借鉴 Codex：明确 Windows EXE 栈预算，并统一异步入口线程、Tokio 工作线程的栈预算，保持既有业务架构。具体数值、代码组织和是否需要进一步缩减栈帧，尚未通过本地修复验证。

本thread按用户要求只整理交接，不修改代码或配置。用户准备在新thread解决本任务，然后回原thread继续008。接手时沿用已认可方向，不重新要求用户从头描述问题。

- 范围：构建栈配置、运行入口、必要的任务边界检查、针对性回归、安装后验证及相关说明。
- 不包含：008功能扩展/验收收口、四项Deferred、模型协议改造、HTTP/TLS库替换、通用运行时框架、全工程重构、终端崩溃恢复机制重做。
- 本交接不新增提交、推送、发布或删除材料的授权；后续沿会话已有有效授权和项目工作节奏判断，不把交接完成当作发布指令。
- 保持权限、取消、错误传播、退出码、日志清理与Call/Output等既有行为；若移动异步入口影响这些边界，先说明具体问题及最小修正。

## 最短阅读顺序与工作方式

1. 工程 [AGENTS](../../AGENTS.md)、[STATUS](../STATUS.md)、工作区 [WORKFLOW](../../../WORKFLOW.md)。
2. 本文；实施时按需读取 [行为契约入口](../contracts/BEHAVIOR_CONTRACT.md)、[界面契约](../contracts/INTERFACE_CONTRACT.md)和 [架构入口](../architecture/ARCHITECTURE.md)。
3. `src/main.rs`、`.cargo/config.toml`、`scripts/dev-install.ps1` / `scripts/dev-install.sh` 及被入口实际调用的相关模块。若涉及运行线程、取消或生命周期，再读取对应契约。

用户已选择工作节奏：集中对齐、范围内连续推进、必要轻量对抗审查、验证后交付，不逐小步重复确认。实施前走查正常、失败及边界场景；测试与改动相称。当前任务是Rust工程，不涉及C++。仓库有CodeGraph索引，理解/定位源码先用CodeGraph；不为本任务重建索引。外部Codex仅作只读参考，不引入源码路径依赖。

## 已确认的故障与因果证据

- 用户在管理员PowerShell/Windows Terminal中，从 `D:\Program\tempHtml` 启动安装版CBA。普通“你好”即可在“正在思考”阶段退出，提示 `thread 'main' (...) has overflowed its stack`；GPT-6.1-Sol与DeepSeek均有问题，不需要执行编辑工具。
- 已用真实崩溃转储定位到异常 `c00000fd`，顶部为 `__chkstk`。GPT/SIWC与DeepSeek/SDK两条路径均经过 `webpki`、`rustls`、`reqwest`代理连接/TLS握手，外层是模型采样、Agent、TUI、`Runtime::block_on`和主线程入口。
- 这些转储显示了较深的正常异步轮询链，没有发现应用层无限递归的证据。TLS是当时耗尽栈的位置，不能仅凭顶部帧认定TLS库有错误。
- SIWC样本日志进入 `model_requested` / `request_attempt_started`，凭据刷新成功、请求阶段已到send；没有响应完成及工具Call/Output。因此不是apply_patch执行阶段失败。
- 安装文件PE32+头已读取：`SizeOfStackReserve=1048576`（1 MiB），`SizeOfStackCommit=4096`。没有发现项目主动缩小栈的设置：项目/祖先/用户Cargo配置与安装参数未设栈选项，实际构建指纹 `rustflags=[]`，检查时相关环境变量也未设置。
- `src/main.rs`使用 `#[tokio::main]`。TUI中已有 `Box::pin` 包裹Turn future，但转储证明实际采样/握手仍由主线程驱动。堆上保存Future不意味着其poll执行和同步调用不占线程栈。
- 崩溃后底部的 `[555;...M` 等内容符合终端鼠标报告控制序列；栈溢出中止绕过正常终端清理可解释该现象。它是伴随现象，不是模型回复。重开终端可清除现场输入状态。

尚未证明：008是否增加了栈压力并把旧程序推过边界；未做改动前后同环境对照。debug构建的栈帧可能更大，但尚未通过本地debug/release对照量化。不得写成“008完全无关”“改release一定修好”或“TLS库有bug”。

## Codex及外部对照结果

本机只读参考源码在 `D:\Program\codex`，核对版本为 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`。异机可按此revision获取官方源码核对，不把本机目录当成运行依赖。

| 核对项 | 证据与含义 |
| --- | --- |
| Windows EXE | `codex-rs/.cargo/config.toml` 显式设置 `/STACK:8388608`，GNU Windows也有相应选项。本机安装的Codex 0.166.0 EXE实际PE头同为8 MiB预留、4 KiB初始提交 |
| 异步入口 | `codex-rs/arg0/src/lib.rs::arg0_dispatch_or_else` 使用 `std::thread::Builder` 建立 `codex-main`，指定栈大小后创建runtime并block_on；注释明确解释避免顶层future落在调用者OS栈上 |
| 工作线程 | 同文件 `build_runtime` 使用 `thread_stack_size(THREAD_STACK_SIZE_BYTES)`；`codex-rs/async-utils/src/lib.rs` 常量为16 MiB |
| 异步边界 | `codex-rs/cli/src/main.rs` 在CLI入口使用 `Box::pin`；`codex-rs/core/src/tasks/mod.rs` 用 `tokio::spawn` 启动会话任务 |

区别：安装版EXE的8 MiB是实测；16 MiB运行线程策略来自上述本地源码，并未测量已安装Codex的运行线程。不能保证Codex永不溢出，也不能认为原样复制预算即可证明CBA修复成功。

外部原始资料（已检索，不是仅凭记忆）：

- [微软 /STACK](https://learn.microsoft.com/en-us/cpp/build/reference/stack-stack-allocations?view=msvc-170)：Windows/MSVC默认预留1 MiB、提交4 KiB，应用可经链接参数明确设置；预留不等于立即消耗同等物理内存。
- [Rust线程栈](https://doc.rust-lang.org/std/thread/)：Rust创建的线程可显式设置栈；主线程栈不由Rust线程默认值控制。
- [Tokio main的non-worker说明](https://docs.rs/tokio/latest/tokio/attr.main.html#non-worker-async-function)：宏标记的顶层函数不是工作线程任务，直接await不等于spawn。
- [Rust官方异步Future内存优化目标](https://goals.rust-lang.org/2026/async-future-memory-optimisation.html)：确认大型/嵌套Future及由此带来的栈溢出是已知问题；不证明本项目具体哪个Future最大。
- [Tokio runtime源码](https://docs.rs/tokio/latest/src/tokio/runtime/mod.rs.html)：有大型Future自动装箱阈值，但并不保证任意嵌套调用在给定线程栈上安全。latest资料不是本地锁定版本的替代品。

## 工作区和原始材料

交接前核对：AgentLab仓库 `master`，HEAD为 `b87d7a07279e6ae6da9c638744ca150c60a21bad`，提交题目 `Add controlled patch editing and per-turn diffs for practice 008`；工作区原本干净，`HEAD...origin/master`左右计数为0/0（本地远端引用，未重新fetch）。本次仅新增本文并修改STATUS入口，未提交或推送。

- 工程：`D:\Program\AgentLab\CodebaseAgent`。安装版：`C:\Users\Admin\.cargo\bin\codebase-agent.exe`。
- 对应构建目录：`target/dev-install/x86_64-pc-windows-msvc/debug/`，内有EXE和 `codebase_agent.pdb`。此前确认安装文件与此目录产物哈希一致；不是 `target/debug`。
- 工具链曾核对为Rust 1.96.1、Windows MSVC x64；锁定Tokio 1.53.1。新thread开始时检查是否变化。
- 原始转储在 `%LOCALAPPDATA%\CrashDumps`：`codebase-agent.exe.29816.dmp`、`.24180.dmp`、`.36520.dmp`（SIWC路径）以及 `.32156.dmp`（SDK/DeepSeek路径）；本次交接确认四个文件仍存在。
- 日志在 `%LOCALAPPDATA%\CodebaseAgent\logs`，首个分析样本为 `cba-log-29816-1793605216170630000-0000020759-00000000000000000000.jsonl`。日志会轮转，未在交接时逐条复验其保留情况。
- 调试器：`C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe`，交接时仍存在。分析入口为 `-z <dump> -y <上述debug目录> -c '.ecxr; !teb; kn 130; q'`，只提取相关符号和栈帧，避免输出整段内存或凭据。

上述EXE/PDB、转储、日志、模型配置、代理状态和原截图均是机器本地材料，没有复制进仓库；转储/日志可能含敏感数据，不得提交。四个转储属原始独有证据，全部保留；现有STATUS、契约、源码为现行事实来源，Codex与官方资料为只读参考。未发现本专题既有交接入口，没有删除/归档/清理任何材料。换机器可以从本文理解任务，但复验原崩溃需要另行取得匹配现场；缺少材料时明确限制，不伪造重现。

## 新thread的具体下一步与验收

1. 核对STATUS、HEAD和差异，再用CodeGraph定位主入口与runtime装配，核对正常TUI、文件resume及其他现有启动分支。以“明确EXE与运行线程栈预算”为已认可方向做一次轻量审查，落实最小方案；具体预算可参考Codex的8/16 MiB，需说明采用理由，不能误称用户已指定数值。
2. 实施针对性修复，复用现有入口与错误传播，不新增通用运行时框架。线程创建/join、panic传播、退出码、取消与日志/终端清理不得因入口移动发生意外变化；配置必须保留平台条件，不能把MSVC参数施加给其他目标。
3. 针对真实可达风险做必要测试及 `cargo fmt` / 相关检查。优先构造可重复、无付费模型依赖的实际入口或子进程回归，覆盖普通模型采样及代理/TLS相关链路；只测mock或在线程栈较大的测试执行器中通过，不足以关闭本故障。若无法确定性覆盖原链路，明确自动化覆盖的边界。
4. 按项目日常入口构建并安装，验证实际EXE的PE栈字段、使用的构建产物/配置及运行线程预算；不能只修改环境变量或切换release后宣布修好。开发构建应覆盖原问题，release对照按必要性决定。
5. 在原Windows终端及相关代理环境验证普通对话，覆盖GPT/SIWC与DeepSeek/SDK；真实模型调用量与凭据沿已有授权，缺少调用授权时保留人工验证待办，不自行扩大调用范围。检查请求能完成、取消/错误能正常返回、退出后终端正常。出现新转储则先读证据，不持续盲目增加栈。
6. 分别报告确定性验证、实际安装运行、两种模型体验及未覆盖限制；更新STATUS中的本故障状态。修复后告知用户可回原thread继续008，不在此新thread自动推进或关闭008。

已交付的008回归结果不构成本修复的验证。下一线程应连续完成本任务的实现与必要验证，不因阶段切换自动结束；只有用户明确要求时才再次制作thread交接。
