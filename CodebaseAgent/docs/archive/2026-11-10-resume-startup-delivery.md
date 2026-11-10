# --resume 启动合流交付记录

本页记录首轮文件路径版；用户随后明确resume应统一接收对话ID，路径入口和外部文件恢复不再作为当前产品语义。后续范围见[修订计划](../practice/resume-startup-plan.md)，ID实现与验证见[修正交付](2026-11-10-resume-id-delivery.md)，当前门禁见[STATUS](../STATUS.md)，不要按下文旧文件示例操作当前版本。

本页保存2026-11-10本轮实施、验证与安装证据，不决定当前门禁。当前动作见[STATUS](../STATUS.md)，确认范围见[启动计划](../practice/resume-startup-plan.md)，现行入口见[CLI能力](../capabilities/cli-views.md)。用户授权按工作节奏实施；本轮只完成resume，不启动主动提前压缩、Subagent协作界面或MCP。

## 实际变更

顶层及`tui`都接受`--resume <file>`；显式`--repo`和`--resume`严格互斥，参数顺序或目录相同都不改变判定；重复目标参数明确报错，并提供三语提示。普通启动仍采用指定repo或当前目录，恢复文件先按启动目录定位相对路径，再以保存的RepositoryBinding启动。

`StartupTarget`将已解析参数和工作区放在同一启动对象中，日志范围、ConfigStore及正式启动共用该对象。移除`managed_tui`产品分流和`run_resumed_tui`整套重复装配；移除仅服务旧路径的`run_with_preferences`和`model_config_text`包装。保留运行时线程/装箱边界，恢复进入公共ModelManagement、ModelRuntime、SessionFactory、TerminalHost和协作组流程。

无模型时，现有打开会话路径仍检查根身份、绑定和权限旁路元数据，保留目标path/id；选模后沿同path准备原Thread。恢复工作区/日志等失败不降级为启动目录新会话。根会话正式open也拒绝子Thread；子方专门恢复入口不受此根入口限制影响。

`ConversationCatalog::owns_path`复用目录原有校验。目录外日志可以原地继续，但不自动纳入目录列表或接受其标题/改名/删除；TitleTasks在发起任务前跳过目录外路径。目录操作的既有校验没有放宽。

## 测试先行与复核

- 新的顶层resume测试首先因旧“必须显式tui”限制失败；重复目标测试首先因旧后值覆盖行为失败，随后实现目标解析与合流。
- 目录归属API先有测试再实现；CLI、无模型恢复与标题回归补充了实际边界证据。
- 第一轮检查参数/目标解析与目录归属；第二轮限定源码复核覆盖日志/ConfigStore/执行绑定一致、配置修复保留目标、目录外操作和子方复验，未发现阻塞。不据静态检查声称真实模型或全部平台已通过。

| 检查 | 结果与范围 |
| --- | --- |
| `cargo test --locked --bin codebase-agent startup_targets_ -- --nocapture` | 先红，复现重复目标被覆盖 |
| `cargo test --locked --bin codebase-agent resume_is_a_managed -- --nocapture` | 先红，复现顶层resume被旧入口拒绝 |
| `cargo test --locked --bin codebase-agent resume_ -- --nocapture` | 最终6通过；包括无模型选择后恢复同Thread、缺权限/子方拒绝、外部日志无标题请求与原有CLI/协作匹配用例 |
| `cargo test --locked --bin codebase-agent tests:: -- --nocapture` | 728通过、18项按原条件忽略、8项不匹配过滤；覆盖应用装配、模型配置、恢复、协作与TUI相邻回归。与上行有重叠，不累加 |
| `cargo test --locked --test cli_views -- --nocapture` | 16通过，覆盖两入口、跨cwd相对日志、目标冲突/重复/缺值先行、配置修复入口、缺失/损坏/占用/失效工作区及既有维护命令 |
| `cargo test --locked --test conversation_catalog` | 12通过、1忽略；Windows符号链接用例因无创建特权（Os1314）需特权环境显式运行，不能视为已通过 |
| `cargo test --locked --lib i18n -- --nocapture` | 8通过，含所有声明消息三语格式检查 |
| 格式/静态检查 | `cargo fmt --all --check`、`git diff --check`及本轮文档链接/锚点检查通过 |

CLI首轮4处测试失败来自测试环境/断言边界，未据此改产品语义：3项旧测试使用宿主默认日志根，额外日志不可写警告影响精确断言，改为隔离应用数据根；锁冲突时允许Catalog预建空目录，断言改为没有新Thread，而不要求完全无目录。修正后整组16项通过。跨目录/配置测试通过已有工作区数据保护在TTY初始化前停止，证明采用保存绑定和受管装配，不把非TTY错误当恢复成功；无模型到同Thread的接续另有运行时测试。

未运行全仓Cargo或Codex参考仓测试，未调用真实模型、读取真实密钥或进行真实Provider验证。窗口交互及完整用户工作流仍待用户体验，不以离线回归代替产品验收，也不认定其他前序待验收主题已关闭。

## 安装与产物

标准入口`powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dev-install.ps1 -NoPathUpdate`成功，构建并安装debug应用与既有MXC helper；未修改PATH。应用产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与安装文件`C:\Users\Admin\.cargo\bin\codebase-agent.exe`的SHA-256一致：

`852FEABF33BD086E99530FC8DAA5AEF9032DA07C522B3A7B7DBF5751A367DDC4`

安装版另外通过4项启动/错误烟测：repo/resume冲突、顶层及tui的缺失resume文件、重复repo参数；均在模型请求前返回相应错误，不触发真实生成。安装路径仅作本机交付追溯，不是源码运行依赖。

用户体验建议从任意其他目录用`codebase-agent --resume <已有根对话.jsonl>`打开，确认工作区/历史正确，并检查设置、模型管理、会话切换及已有协作入口。保持现有实际配置和对话，不以自动发消息方式制造验收结果。
