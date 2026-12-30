# 运行时栈修复与验证

2026-11-02。本记录保存本次故障修复的实现与验证快照；当前动作归[STATUS](../STATUS.md)，修复前诊断及原始材料位置见[交接](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/docs/archive/runtime-stack-handoff.md)。本次未推进或关闭008。

## 原因与实现

原安装版在普通GPT/SIWC及DeepSeek/SDK对话中主线程栈溢出，EXE预留仅1 MiB。真实转储显示有限深度的异步调用和代理/TLS握手，没有发现应用无限递归；TLS是耗尽位置，不据此判定TLS库错误。入口外层的debug栈帧也占用明显空间，因此同时降低入口开销并明确运行预算。

- `src/main.rs`：同步`main`只进入运行时入口；原应用流程保留为`application_main`。入口分发装箱，普通受管启动与文件恢复分别装配；文件恢复函数为原逻辑提取，配置/仓库/Thread校验顺序保持。
- `src/runtime_entry.rs`：在命名为`cba-main`的16 MiB线程中创建runtime和顶层Future，装箱后`block_on`；Tokio工作线程与阻塞池沿同一16 MiB设置。join返回原退出码，panic通过`resume_unwind`继续传播，不重复运行hook。
- `.cargo/config.toml`：Windows MSVC `/STACK:8388608`，Windows GNU对应`--stack`；不向其他目标传入Windows链接参数。预算参考交接所核对Codex的8/16 MiB并为debug异步/TLS路径留出余量，不声称该值能保证任意调用永不溢出。

应用、终端和日志资源仍在应用流程内结束，随后销毁runtime并join。未添加会话spawn、通用运行时框架、重试或模型协议变更。

## 开销测量

本机Rust 1.96.1、Windows MSVC x64、Tokio 1.53.1、debug构建。Future大小通过临时只构造不poll的测试测量，测完移除；栈帧通过匹配PDB的CDB反汇编函数序言读取，不能把Future大小当实际栈峰值。

| 测量项 | 修复前 | 修复后 |
| --- | ---: | ---: |
| `run`分发Future | 33,776 B | 2,632 B |
| 受管TUI Future | 31,136 B | 31,136 B |
| 新`application_main` Future | 原宏内部未单独测量 | 920 B |
| `run`轮询单帧固定栈分配 | 153,056 B | 61,680 B |
| OS `main`单帧固定栈分配 | 104,416 B | 40 B |
| 新`application_main`轮询单帧固定栈分配 | 原宏内部未单独测量 | 10,680 B |

这些是特定构建的局部测量，不是整个请求的峰值，也没有量化008引入的增量。它们证明入口边界调整消除了实际开销，不能仅归因于加大预算。

## 自动化与原生验证

145项通过：CLI 13、日志子进程5、PE栈字段1、入口/线程/退出码/panic子进程3、Turn取消9、TUI 114。另2项TUI导出及1个仅供父测试启动的子进程入口按原/声明设置忽略。运行了`cargo fmt --all --check`与`git diff --check`。

PE回归在预算修改前确实失败，读取到1,048,576 B；修改后通过。入口测试在子进程中将`RUST_MIN_STACK`设为1 MiB，再核验Future工厂所在命名线程、Tokio任务与阻塞任务；Windows `VirtualQuery`结合线程栈边界读取的预留均为16 MiB。非零退出码测试精确断言42，panic测试验证应用guard销毁和hook仅执行一次。

CLI首轮有3项因默认用户日志目录写入失败而未通过；改用本任务隔离的可写`LOCALAPPDATA`后，13项全通过，没有为测试修改产品日志策略。

原生ConPTY驱动真实debug EXE，逐字输入并单独发送Enter，避免粘贴突发识别影响提交。隔离本地服务验证了：

- Custom与DeepSeek SDK普通HTTP SSE对话完成，持久记录`assistant_message_committed`和`turn_completed`；安装版也单独通过SDK场景。
- HTTP400形成`turn_failed`并回到界面；挂起请求后Esc形成`turn_cancelled`，无`model_failed`。
- 本地代理CONNECT200后，自签TLS被正常拒绝，代理/服务端均记录握手事件。

上述场景正常Ctrl+C退出、退出码0，无强杀；捕获到关闭鼠标报告、关闭括号粘贴、退出备用屏幕的控制序列。HTTP和自签拒绝在基线也通过，未用它们冒充原TLS成功链复现。匿名example.com探测只得到连接失败，不作为TLS成功证据。

## 安装与真实模型

按`scripts/dev-install.ps1`先构建并隔离安装，再以`-SkipBuild -NoPathUpdate`更新原日常安装路径。使用`target/dev-install/x86_64-pc-windows-msvc/debug/`产物，安装EXE与构建EXE的SHA256均为`2c2ada8b1fcea03231b721347180b38afc13a12f871ce0dd2c6ae40ea5c4e5a2`。实际PE预留8,388,608 B，初始提交4,096 B，未切换release或依赖环境变量绕过。

用户明确允许最多4次模型请求，含两次普通问候及各一次可能的自动标题。使用现有配置和账号、不复制凭据，在原启动目录`D:\Program\tempHtml`、既有代理环境下，通过ConPTY验证安装版：

| 链路 | 普通对话结果 | 退出/清理 |
| --- | --- | --- |
| GPT-6.1-Sol / SIWC，`model-11` | 一次请求完成、无重试，`model_returned_final` / `turn_completed` | 退出0，无强杀，三类终端清理序列完整 |
| DeepSeek flash / SDK，`model-1` | 一次请求完成、无重试，`model_returned_final` / `turn_completed` | 退出0，无强杀，三类终端清理序列完整 |

两者都触发既有自动标题路径，未另发探测或编码任务。会话、日志和终端捕获保存在忽略的`target/stack-investigation/`：真实运行目录为`real-model-11-1793608403`、`real-model-1-1793608513`；安装版离线SDK目录为`conpty-installed-sdk-http-1793608451`。一次性`conpty_probe.py`及`real_model_probe.py`仅为本机验证材料，不是产品命令或可提交凭据配置。原四个CrashDumps完整保留，旧匹配EXE/PDB另保存在本机`baseline/`以免构建覆盖符号证据。所有原始转储、真实日志/终端捕获均不提交。

## 验证边界

本次两条真实模型链已恢复普通对话，局部开销降低与实际预算均有证据；没有建立自动化、无网络依赖的原始成功TLS栈溢出复现，也没有前后相同真实请求对照或全请求栈峰值测量。Linux/Windows GNU配置仅静态检查，未交叉构建；原Windows Terminal前端的用户人工体验仍待确认。后续出现新溢出应先分析新转储，不盲目加预算。

本次真实问候只验收栈故障，不验收008真实编码任务、编辑能力体验或学习者理解。修复后可回原thread继续008。
