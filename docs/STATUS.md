# Clew 当前状态

截至 2027-01-01，主线版本为 `v0.1.6`（原 `v0.1.5` 标签保持不动）。功能和专属行为见[能力索引](../capabilities/README.md)，跨能力约束见[共享契约](contracts/BEHAVIOR_CONTRACT.md)。

网络模块已按 [宿主出站网络契约](contracts/HOST_NETWORK_CONTRACT.md) 完整对齐 Clew 自有宿主传输。待 LC 实机体验：Windows 原生 PAC/WPAD 与系统/环境路由切换、macOS 实际系统 SOCKS/绕过、真实服务授权与模型调用；隔离夹具及交叉编译不代表上述实际网络验证。Vertex ADC 官方凭据链已接入同一宿主传输（GCE/AWS metadata保持官方直连）；真实Google Cloud账号、各实际ADC凭据类型和真实网络环境仍待实机体验。

已排入但尚未启动的工作见[计划清单](planned/README.md)。

## 基础接入待实机确认

本轮基础层已按[模型服务能力](../capabilities/model-services.md)、[宿主网络契约](contracts/HOST_NETWORK_CONTRACT.md)与[凭据存储指南](guides/credential-storage.md)更新：代理成功缓存短时刷新、逐条容错及自动代理回退；macOS SIWC 与可重试续期；模型目录前向兼容、元数据提示而不硬拒；目录/登录按目标作用域合并；可选依赖故障不阻断启动，旧会话兼容时跟随原 profile 的模型/协议修改。

交付验证使用隔离配置、合成目录/OAuth/模型响应与原生本机测试组件，不涉及真实付费模型、账号授权或日常安装替换。仍需分别实机确认：Windows 原生 PAC/WPAD 与凭据管理器、macOS 实际系统代理切换和 Keychain 锁定恢复、真实 SIWC 登录/轮换与各厂商目录/推理档位，以及完整 Desktop/TUI 操作体验。目录缺失的元数据继续显示未知，不代表供应商真实支持或不支持。

## 对话循环、压缩与持久化恢复

[运行时](../capabilities/agent-runtime.md)与[恢复能力](../capabilities/durable-thread-recovery.md)按默认路径收口：每次采样独立超时，实报压缩用量独立落账；重复同一工具三次先纠偏、继续重复则暂停；Stop 耗尽保留正文，PostToolUse 反馈交回模型。瞬时写入失败不再永久锁死会话，下一次用户明确输入可在原租约下恢复，但不自动重放工具。

跨协议压缩按公开文本降级，历史轻度损坏可告警读取及恢复，保留可核实的最新摘要与工具配对；不伪造成功输出、不放松核心身份矛盾。Rewind 增加大文件/差分上限、Git 超时和按需清理；真实软链恢复受操作系统权限约束，缺权限时明确失败并保留原物，不用普通复制冒充软链。Fork 权限仍重置 Ask，手动标题仍优先。

本轮验证为隔离数据、合成模型、本机真实文件/Git/子进程与生产 Agent 循环定向回归，不代表真实供应商、Windows 原生锁占用/OneDrive/软链权限、可见 Desktop/TUI 或 LC 体验验收；不替换日常安装，不自动发版。具体合同见上述能力入口及[持久化契约](contracts/PERSISTENCE_CONTRACT.md)。

## 工具、补丁与审批执行

日常命令默认120秒，结果按JSON预算提供约16KiB内联输出；读取最多2000行仍受32KiB限制。宿主子进程保留普通开发环境并剥离敏感键名。补丁整Call先计算与预检全部操作再写入，内容/目录冲突在写前拒绝；磁盘Commit失败仍报告真实部分结果，不承诺跨文件事务。自动审单不可用转人工，最终权限、单次令牌及沙箱边界不变。详见[读取工具](../capabilities/bounded-repository-access.md)、[文件编辑](../capabilities/coding-edits.md)及[命令与审批](../capabilities/restricted-commands.md)。

平台待验：Windows完整Rust→PowerShell→MXC启动链、离线SMB/未就绪卷与原生ACL/Job Object；独立PowerShell原生fixture及Windows交叉检查不替代完整客户端验收。真实供应商自动审单、可见TUI/Desktop人审和日常安装仍待体验。本轮不更改版本标签或替换日常应用。

## 浏览器边界待确认

[浏览器原生边界审计](archive/deliveries/2026-12-31-browser-boundary-audit.md)已在Mac隔离环境完成：默认现有TUN Fake-IP下公开HTTPS/CDN/WSS和本机直连开发页/HMR通过；Stop保留手工状态及Agent新Guest origin生命周期回归通过；任务正常结束或Stop后归还页内同区跨源跳转权限。公开分区跟随Chromium系统代理，真实系统HTTP/SOCKS代理、PAC、Windows、整套可见UI/用户日常体验仍待确认。

## 本轮工程交付与待验边界

- [模型底层协议及终态计量](../capabilities/model-protocols.md)：四批按 LC 确认的成熟方案口径收口，Chat、Responses/SIWC/Go、Messages、GenerateContent 对明确输出触顶／拒答／上下文溢出等终态分类，保留已报告的计量和严格原子工具准入；普通 usage 按真实 attempt 持久去重。macOS 隔离定向 lib 223/223、终态投影 2/2、Responses 状态 17/17、实际本地压缩路径 2/2、真实 app-server stdio 17 场景回放通过（首次冷复跑曾超出原7秒测试期限，未降门槛，复跑通过），Desktop 16/16 与 typecheck、UI 边界通过。Windows 原 0.1.5 Caldera/Qwen 16384 token 现场日志与源码证据明确支持触顶误分类，但原始 SSE 未留存；真实 Windows、供应商服务、日常客户端及 LC 体验仍待实机验收，不用 synthetic provider 冒称真实账单或付费模型联调。

- LC 委托的四协议离线终审确认原四批达标，补收口两处 Responses 尾项：未知非空 phase 安全按未标注处理并从原生回放丢弃，无明确 final_answer 时已完成正文不因另一条已知过程消息被隐藏；明确 response.incomplete 超窗原因允许既有一次压缩恢复并保留实报 usage，未改变普通已生成服务错误的既有分类。隔离定向协议47/47、宿主39/39、原生/冷回放18/18、实际压缩2/2（含新 Responses incomplete 恢复）及真实 stdio 17 场景复跑通过；首次冷运行仍曾达原7秒夹具期限，未降门槛。真实供应商、Windows 与日常UI未验边界不变。
- [TUI 大历史布局](guides/tui-performance.md)：移除重复行缓存，Mac release 三轮对照的整套基准峰值 RSS 中位下降约 329 MiB（25.7%），10,000 回合宽度重排下降约 7.4%；追加本已约 0.2ms，未将旧基准的 138ms 当本轮收益。全量网格、复制、选择与锚点等价回归已验；LC 已确认第一批 Windows 终审通过。真实终端传输/鼠标/系统剪贴板及 LC 观感不由无界面测试替代。
- [上下文用量观测](guides/context-usage.md)：TUI/Desktop 显示最近 32 个已计量普通请求的缓存趋势、前缀变化与四类客户端估算，旧记录缺项显示未知，缺缓存写入时不重复显示未报告。Mac 组件实跑已验；LC 供给 Windows usage lib 36/36、bin 12/12 及 Desktop typecheck/护栏终审通过。真实供应商缓存行为与估算准确度仍待验。独立计量已覆盖普通请求失败/重试的实报用量，不改变工具准入或上下文锚点。
- [轻量编码 Eval](guides/coding-eval.md)：独立 `clew eval` 默认离线四题、baseline diff、错误续跑及合成 `--live --profile` 传输在 macOS arm64 已验；LC 已供给 Windows 构建真实 mxc-helper 后 13/13 终审结果；真实付费模型未验。缺 helper 明确分类，测试可用 MXC_TEST_HELPER。离线脚本与合成供应商不代表模型自主质量验收。
- [架构热点复测](research/2026-12-31-architecture-hotspots.md)：双端基线已实测（Windows为LC提供），A03普通耐久提交单在途隔离、A02增量校验后原位append已在Mac回归；相邻实盘256项下Stop/Ping由约1.08秒降至约1.4/1.3ms，终态约1.10→1.07秒，首轮波动见实测记录；A02最大样本分配161.8MB→50KB。A08按LC确认不新增队列上限/丢弃。LC 供给 Windows 修复后终审通过：A03 Stop/Ping 197.5→3.0ms，A02 大样 2.89→0.094ms、161.8MiB→49.8KiB，A08 有序排空。A04/A09 不单独大拆。

- LC 已在 `90cc6f67` 修复旧 stdio 压缩夹具：原助手正文合计仅 44 字节，保留原意后压缩增大触发合法 `IneffectiveReplacement`，另补齐四类估算断言；LC 提供 Windows 全套 app_server_stdio 13/13 通过。此为用户终审证据，不替代后续候选复验。

## 显式规则、Hooks 与项目记忆

- 显式用户命令规则沿用 Codex execpolicy 的 Starlark 语义、逐片段最严决策和持久前缀审批，双端提供管理入口。Ask / Auto 普通非危险命令保持原有免审默认；显式 allow 只替代危险 fallback，不覆盖 prompt / forbidden 或扩大资源沙箱。操作与限制见[审批指南](guides/permission-approval.md)。
- [生命周期 Hooks](guides/lifecycle-hooks.md)覆盖四类核心事件、三层配置、项目内容哈希信任、额外人工确认与有界后台反馈。用户全局配置默认可信；不把 Hook 放行当作工具执行授权。无配置不启动子进程。
- [项目工作记忆](guides/project-memory.md)接入生产上下文和受控工具，TUI `/memory` 与 Desktop 可浏览、编辑、搜索、删除与关闭；索引在下一任务轮刷新，跨绑定工作区隔离。提升到 AGENTS.md 必须完整预览并经用户确认，普通私有记忆无需模态审批。

三项已完成 macOS 隔离候选的生产入口验证：实际 Electron/Rust 规则管理、持久前缀审批（不同尾参数的同类命令免审）、Hooks 信任及内容变更失效、项目记忆保存与原生确认提升均通过；应用侧使用合成模型及隔离数据，未调用真实付费模型或替换日常安装。新增相关 stdio、生命周期及回归套件串行 66 项通过，原有 Desktop 数据测试 5 项失败在同条件基线复现。LC 的 Windows 复核已通过全目标检查、项目记忆、审批、项目规则与管理面板定向测试；发现的绝对路径测试、规则替换前句柄关闭、PowerShell UTF-8/快退结果保留与首次记忆提升空行已修正。Hooks 的单元、Agent 循环与生产 stdio 套件不再整文件屏蔽 Windows，可按 [Hooks 指南](guides/lifecycle-hooks.md)复跑。此次纠偏的 Windows PowerShell/Job Object 与原子文件替换仍待原生复验；Mac 实测及 Windows 交叉检查不能代替，真实供应商和日常安装体验仍未验。

## 插件与 MCP 待实机确认

MCP/插件底层已按[通用 MCP](../capabilities/mcp-client.md)及[本机插件](../capabilities/local-plugins.md)完成兼容收口：坏服务/目录项按条隔离、手动只读信任默认关闭、会话重建不重放工具、图片缩放与独立服务并发、目标作用域登录/更新、保留旧刷新凭据、外部清单和便携升级确认。Linux Secret Service 与私有文件回退已接入[凭据存储](guides/credential-storage.md)，不再作为延期能力。

验证使用隔离配置、假凭据、回环服务与生产 Agent/app-server 入口，不代表真实账号或任意第三方兼容。Windows 原生文件占用/DPAPI/MTA/OneDrive、Linux 实际 Secret Service/浏览器授权、完整 Desktop/TUI 和用户体验仍待分别确认；没有替换日常应用、改标签或发版。反馈注明平台、客户端、版本及实际结果，诊断只保留脱敏信息。

- **真实账号**。在已连接的 GitHub 和通用 [MCP OAuth](../capabilities/mcp-client.md) 服务上，遇到续期超时或临时故障，恢复连接后再发起只读操作，确认可以按需续期。服务明确拒绝旧授权时应提示重新登录。原业务调用不自动重放。
- **Desktop**。更新可用的外部插件后，在插件详情[恢复前版](../capabilities/local-plugins.md#recovering-an-external-package)。核对原有停用选择和工具限制，确认旧凭据与执行授权未恢复，重新授权后再试用。
- **TUI**。在根会话委托 Agent [诊断和维护插件](../capabilities/local-plugins.md#plugin-maintenance-in-a-root-session)。询问状态时不启动服务。在询问模式下先拒绝再批准同版修复，确认拒绝时文件不变，成功后停用的插件仍停用。

## 接手入口

| 关注点 | 权威入口 |
| --- | --- |
| Desktop 日常流、右侧工作区、批注、会话输入 | [桌面能力](../capabilities/desktop-local.md)、[桌面架构](architecture/desktop.md)、[共享 H5 预览](../desktop/preview/README.md) |
| 模型接入、图片输入、用量及缓存 | [模型服务能力](../capabilities/model-services.md)、[模型协议](../capabilities/model-protocols.md) |
| 插件维护、恢复与工具接入 | [本机扩展与插件](../capabilities/local-plugins.md)、[通用 MCP](../capabilities/mcp-client.md) |
| 工具、命令、运行、规则与会话恢复 | [运行时能力](../capabilities/agent-runtime.md)、[子 Agent](../capabilities/subagents.md)、[项目规则](../capabilities/project-instructions.md#行为规则) |

暂缓项和重启条件由 [DEFERRED.md](DEFERRED.md) 维护。原实施方案与固定证据见[归档索引](archive/README.md)与 Git 历史，不在本页重复维护逐批流水账。

## Turn 恢复、受管并行与交付验证

第三批三项接入默认生产入口，按实际影响面验证，不要求用户把工作区清空再使用：

- Turn 级 Rewind：Git 独立影子快照与非 Git 编辑前像；TUI `/rewind`、空输入双 Esc、Desktop 消息恢复入口提供代码/对话/两者三模式，先预览、冲突确认并保留保护快照。
- 受管 worktree：显式子代理隔离及新建/分叉入口，绑定范围随子目录保留；无改动自动清理，有成果保留并显式合入，冲突不污染目标。仅处理 Clew 标记的目录，不动用户自建 worktree。
- [交付前验证](guides/delivery-verification.md)：默认关闭、项目配置哈希信任、会话开关、检查失败默认两次纠正与可选只读审查。最终未通过仍保留代码与完整本地输出证据；Stop Hook 不重置验证预算。

Mac 隔离数据的定向软件与实际组件验证记录随交付提供；Windows 原生工作树/Job Object、真实供应商审查质量、日常安装及 LC 主观体验仍待确认。交叉编译、合成模型与浏览器组件验证不代表这些场景通过。不替换日常应用。
