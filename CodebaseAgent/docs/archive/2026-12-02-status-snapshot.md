# 2026-12-02 状态快照

本文保存治理前 `881bfd9` 的状态页内容。正文中的活动、分支、下一步及验收表述均反映当时的记录。当前工作和未决验收见 [STATUS](../STATUS.md)。

本文只拥有当前阶段、活动切片、推荐动作和门禁；延期主题及重新启动条件见[Deferred](../DEFERRED.md)。稳定规则见[行为契约](../contracts/BEHAVIOR_CONTRACT.md)，当前能力见[能力索引](../capabilities/README.md)，交付经过及原始验证记录见[Archive](../archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | 桌面基础、后台通知、已批准 MCP 范围与 Windows 试用修复已合主。 |
| Active | `feature/cba-gui-visual-polish`：单列项目侧栏、跨平台三层工作面、标题与审阅工具组；[验收点](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-workbench-layout.md)。不改变会话、模型、设置或 MCP 机制。 |
| Recommended action | Windows 试用重点复核两种主题、审阅开合和窄窗、工具焦点及原生标题控件。按项目约定先合主再给 Windows 验收，保留分支与工作区，不重启用户应用。 |
| Delivery constraint | 独立安装、同源 Rust、同用户配置/历史；不同会话并行、同会话仅一位执行者；不做守护进程、远程服务托管、云任务或运行中接管，不借 GUI 扩权。 |
| Open verification | 安装入口与日常交互按平台记证据；只有模拟模型、测试或单平台证据的，不外推为真模型或双端验收。 |

## Active

### 桌面会话权限（2026-12-02）

桌面输入框沿用 TUI 的 Rust 审批档位。新对话使用当前进程选择，已有对话读取并保存各自档位，全局初值由设置页维护。Windows 上以 Electron、Rust 和隔离模型验证了完全访问确认、先选模型再切档、对话间隔离、运行中切档和释放后读取持久档位。用户体验待确认，见[桌面能力](../capabilities/desktop-local.md)。

### MCP 同会话刷新（2026-12-02）

[渐进实施计划](plans/cba-mcp-integration-plan.md#渐进实施与验收)已按试用反馈拆开 MCP 运行时刷新与声明，并对齐 Codex 的普通工具审批路径。使用普通 OpenAI API `gpt-6.1-sol` 实测了固定顶层工具表与追加声明同时生效，追加请求命中 1,856 个输入 token。原 Thread 的 Agent Board 回归由用户试用。支持范围和旧窗口基线边界见 [MCP 能力](../capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新)。

[旧会话和多协议切片](plans/cba-mcp-integration-plan.md#旧会话和多协议的后续计划)有旧 Thread 两次恢复及原 Call/Output 回归。官方 `gpt-6.1-sol` 接受同名追加但仍使用顶层旧参数，现对这类变更撤回旧定义的执行资格。Custom Chat Completions 新窗口的固定 MCP 入口已覆盖请求前缀、实际回环审批和撤回。新行为的桌面、TUI 真实模型体验与其他端点缓存命中待验。 [MCP 能力](../capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新)

Windows 试用反馈中的本地 MCP 缺口已补齐。MXC 受管 STDIO 使用独立启动配置和协议管道，Windows 原生诊断、逐次审批和进程回收已验证。`pattern` 已接入共享参数校验，Agent Board 五个工具通过发现并启用，只读调用在隔离看板通过。生产模型服务的体验待确认，详见[实测记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/mcp-stdio.md#agent-board-参数校验)。

### 系统内置Skill架子（2026-12-01）

`feature/cba-system-skills`提供随二进制分发的System来源，复用现有按需读取、同名身份及各端共同装配，不扩GUI协议。用户已同意以OpenAI产品文档Skill为参照的首版内容方案；`cba-docs`现含简短入口和介绍、对话协作、配置定制、排障四份包内文档，全部显式加入内嵌清单。此feature单独交付，不自动合主线；首版已做静态校验，新增正文/引用懒加载及引用文件修复回归待有Rust环境执行，尚未安装或做真实模型选用验收。当前机制及已测/未测边界见[系统Skill证据](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/system-skills.md)。

### 模型接入保存位置与数据分类（2026-11-12）

用户已确认本轮通过，存储拆分、`.cba`根与保留数据搬迁验收关闭，见[验收记录](../archive/2026-11-12-model-access-storage-delivery.md#用户验收与收口)。原计划归Archive，不再作为待确认或实施入口；当前保存位置及脚本用法见[本地数据指南](../guides/local-data.md)。不据验收推断旧模型清理脚本已执行；非Windows受保护凭据后端按[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#非windows受保护凭据后端)保留，不重开既有接入生命周期或扩大其他专项验收。

### 终端标题动效（2026-11-12）

用户确认既定标题动效工作节奏，要求编译、替换安装、提交推送。实现沿现有TerminalHost/WindowTitle边界，真实Ask优先显示静态`[?]`，运行及首问启动承诺显示300ms圆点单向循环动画，完成/失败/取消结束清除；取消中保持工作标记。复用活动tick，标题更新不依赖正文可见性或请求正文重绘，独立轻量复核无阻塞。TUI回归512项通过、11项忽略，格式及差异检查通过；Windows标准脚本已构建并替换安装。首问同步装配区间保持上一帧，不为动效新增后台执行线程；实际标签页、任务栏预览及退出恢复待用户体验。规则、职责及具名验证见[标题动效证据](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/tui-conversation.md#标题动效)。

体验修订：针对用户反馈的比例字体宽度变化和速度过快，改为每300ms移动一格的固定三格圆点；用户另确认等待操作使用静态`[?]`。相关标题回归12项通过，格式与差异检查通过，已重新构建并替换安装；真实标题栏效果待重启体验。

顺序修订：用户确认`[●··]`→`[·●·]`→`[··●]`三帧单向循环，保持每帧300ms；时间回归覆盖两轮循环及900ms回到首帧，标题模块3项测试、格式及差异检查通过。本次只提交推送，不执行安装替换。

后续安装：用户明确要求安装后，已重新运行Windows标准构建安装脚本；三帧单向循环现已替换本机程序，安装文件与构建产物SHA-256一致。尚未制作对外分发包。

### 输入溢出底部间距修复（2026-11-12）

用户要求保留右下角可见行范围提示，仅修正多行输入溢出后底部间距跳变。普通界面快捷提示现在始终紧接输入卡片，行数提示不再增加卡片外空行；低窗口及弹窗规则保持原样。三语5行到6行边界、光标及缩放等TUI回归510项通过、11项忽略，`cargo fmt --all -- --check`与差异检查通过；Windows标准脚本已构建并替换本机安装。待用户重启CBA体验，不以字符网格测试代替真实终端验收。当前能力及回归入口见[底部间距](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/tui-conversation.md#底部间距)。

### MCP前延期项选择（2026-11-10）

用户接受以下三项并要求一个个处理；第1、3项已验收收口，第2项已完成技术交付待体验：

1. `--resume`整理与会话装配收敛：用户使用提供的已有对话ID后确认验证通过，已收口；两种写法统一完整ID，现行入口见[CLI能力](../capabilities/cli-views.md)，证据见[验收记录](../archive/2026-11-10-resume-id-delivery.md#用户验收与收口)。[原计划](../archive/resume-startup-plan.md)已归档，不作为新开工入口。
2. 会话任务结构与主动提前压缩：已按[渐进计划](plans/session-task-compaction-plan.md)先调整普通任务结构，再完成CompactTask、持久任务类型和TUI输入接续；已安装待体验，见[交付证据](../archive/2026-11-10-manual-compaction-delivery.md)。远端原生压缩等保留差异见计划末节。
3. Subagent只读协作界面：用户明确确认该Deferred完成，已从待启动索引移除；验收范围及保留边界见[收口记录](../archive/2026-11-10-subagent-collaboration-ui-delivery.md#用户验收与收口)。原U1–U5计划已归档，不再安排实施或验收。

下一功能阶段为MCP。动态工具声明、审批/活动展示、连接生命周期及条件性Skills工具依赖统一按[联动评估入口](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#mcp阶段联动评估)设计，具体优化仍按证据选取，不将全部延期项变成MCP前置。

### SDK扩展渐进计划（2026-11-09）

用户已确认官方接入自动选协议、Custom保留两格式、Go必须支持，并接受脏基线优先的[渐进计划](plans/model-provider-expansion-plan.md)。P0独立文档基点`f6ed7d9`、P1 DeepSeek `3086576`、P2 MiMo `ae96020`已归档；P3 Go已实现目录、真实嵌套资料、Responses生成及全部调用方稳定Thread Header。旧显式Chat不迁移，未知/覆盖地址不套官方默认保证。P0/P1及P2/P3轻量复核完成，Go真实生成URL回放scope及DeepSeek官方root识别问题已修正，无已知阻塞。

相关模型114、状态15、配置/UI86、目录/资料/诊断26及独立上下文/标题、本地化检查通过；生产组在最后统一生成路径后再跑24项通过。一次并行日志断言波动及准确测试范围见[交付记录](../archive/2026-11-09-provider-expansion-delivery.md)。Windows标准脚本构建安装成功，实际dev-install产物与安装文件SHA-256一致。未读取真实凭据或调用生成接口，公开Go目录GET不代表订阅权限或网关保真已验收。用户随后选定P4前三家，百炼暂不需要：沿推荐范围采用Kimi国际标准API、GLM国内标准API、MiniMax国内标准API，Coding Plan/其他地区不扩展。GLM没有已核实动态目录，采用明确来源的官方参考3型号；新增membership来源区分账号实测，覆盖地址不猜/models。P4已完成：模型123、目录/资料/诊断30、SDK35及配置23/表单26/选择器37、预算11、本地化8项相关组通过（存在重叠，不累加总数）；标准构建安装和实际产物指纹一致。集中复核的MiniMax目录疑问已由新的一手国内正式GET文档排除，证据见[交付记录P4](../archive/2026-11-09-provider-expansion-delivery.md#p4已选kimiglmminimax)。本批技术回归/安装已完成，不迁移用户配置、不读取真实密钥或调用生成；真实体验与理解复核仍待用户，不将全部平台/模型质量或套餐支持写成已完成。
SDK断开、Custom编辑/删除与服务隐藏及按轮配置读取已另行交付，并于本轮经用户确认通过；现行入口见[模型服务能力](../capabilities/model-services.md#ms-021-接入生命周期与按轮采用)，来源及验收见[记录](../archive/2026-11-09-model-access-lifecycle-delivery.md)。

### 项目规则发现与文件候选增强（2026-11-09）

用户选择的[根标记/fallback方案](research/2026-11-09-project-rule-discovery.md)和[@文件候选方案C](research/2026-11-09-at-file-ignore-policy.md)均已实现。前者增加用户级发现配置，保持权限/预算/Session快照，子方继承已捕获策略；后者在候选框按F9显式包含忽略项，关闭恢复默认，旧结果失效且活动Turn不新扫描。60项相关测试通过，格式和差异检查通过，Windows日常构建安装成功且SHA-256一致；未调用真实模型、未做完整平台验收，用户体验待确认。不增加trust、全局fallback、路径直达或非Git默认变化。交付与验证见[本轮记录](../archive/2026-11-09-rule-discovery-and-file-search.md)。

### 全局权限初值设置与Deferred核查（2026-11-09）

`/settings` → “新对话默认权限”已保存到全局`permissions.mode`；空白页显式选择、本进程临时默认及已有Thread档位均保持原语义。48项独立相关回归通过，另1项既有导出测试忽略；格式与差异检查通过，Windows日常安装成功。用户体验尚未确认，未调用真实模型。验证及安装指纹见[本轮记录](../archive/2026-11-09-deferred-review.md)。恢复详情候选经核查无独立需求已移除；随后选定的根标记/fallback与@候选增强见上节，剩余延期统一见DEFERRED。

此前权限专题已移至下方Closed。以下保留其他独立主题的既有状态，不因本次交付自动收口。

### Skills已验收收口（2026-11-05）

用户明确确认Skills部分通过，S14/S22-D关闭。新会话首次预检顺序缺口已在`ffe0c98`修复、推送并替换；随后两轮人工对话确认显式正文送达与skill_catalog分区追加。证据、缓存指标和实测限制见[交付及验收记录](../archive/2026-11-05-skills-sync-delivery.md#用户验收与收口)，不再从旧计划启动。尚余七项增强及条件见[Skills Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/SKILLS_DEFERRED.md)。

### World State机制优先（2026-11-05）

用户最新决定覆盖原先以S22-D包裹全链路的推进顺序：先独立梳理并推进World State机制，Skills本身随后接入。参考见[机制核对](research/2026-11-05-world-state-mechanism.md)，原[渐进实施计划](plans/world-state-plan.md)及[交付验证记录](../archive/2026-11-05-world-state-delivery.md)保留基线与执行证据；参考仓测试未运行。现行行为归[World State契约](../contracts/WORLD_STATE_CONTRACT.md)。World State原首轮环境分区只含绑定工作区与平台，权限及能力说明已迁移；随后Skills已接入，项目规则仍沿原投影。文档已登记字段级更新、持久存储优化及各自启动条件，S22-D随后已单独验收关闭，S23和项目规则后续仍保留。

技术实现为`b021b12`，当时的验证和安装指纹见交付记录；后续Skills已在其上接入，后续安装与Skills验收见交付记录。Skills已明确验收；World State独立专题未收到单独验收结论，不将本次Skills确认扩大到其全部边界。

### 对话用量持久化与重启恢复（2026-11-05）

实现提交为 `cab24a5`。计量元数据及失败顺序归[持久契约](../contracts/PERSISTENCE_CONTRACT.md)，统计入口与范围归[模型服务能力](../capabilities/model-services.md)。本轮核心 usage 23 项、库 332 项、应用 622 项（17 项既有忽略）及恢复/压缩/原生 Responses/子方恢复 58 项通过；本地化 7 项及格式、差异检查通过。应用与安装产物 SHA-256 一致，完整记录见[交付与排障记录](../archive/2026-11-05-recent-delivery-history.md#对话用量持久化与重启恢复2026-11-05)。这些是当时的验证结果，本次文档治理未重跑代码测试。

验证限制：额外 CLI 检查 9 通过、4 失败；沙箱日志不可写及启动保护旧文案断言在修改前安装版亦可复现，本轮未修复这些既有问题。该用量交付未自动调用真实模型。独立待验收为同一对话检查/usage、重启及追加请求累计；旧头缺少计量声明时应显示历史不完整，不应显示补回旧用量。

### 前序交付仍保留的验收边界

以下均已有技术交付，不作为再次实施的队列；没有记录用户确认的部分继续保持未验收。发现新问题时按对应实现与新日志处理，不回退到旧排障步骤。

| 主题 | 当前证据与待验证范围 |
| --- | --- |
| 模型选择器与自动预算 | `0f7cb90`、`04871e4` 已实现并随后安装；用户重启检查简繁英、宽窄窗口及 F6 采用/应用流程。旧 profile 不凭猜测迁移，目录刷新与运行快照应用分开 |
| Responses 原生思考与 Custom 档位 | `223ae9f`、`1a5d1fe`、`76d732b` 已交付；公共诊断与 done 密文权威来源修复已安装，用户曾反馈暂未再报错，仍需实际 Provider 继续验证。旧未知事件及 SIWC 服务端根因继续见 [Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#gpt账号偶发responses未知事件拒绝)，不认定全部同因或全部关闭 |
| 缓存显示与 Skill 固定前缀 | `09b2df6` 已安装；用户后续样本 31 请求、累计命中 94.7%、最近 87.2%，仅代表该测试链路。OpenAI API 多轮、其他接入及目录变化场景未据此统一验收；完整Skills同步已随S22-D单独验收；不据此承诺所有接入的缓存收益 |
| 编码默认行为与项目规则 | `8734a39`、`d70f6f1` 已交付并安装，确定性接线/容量/恢复回归通过；真实模型对小 bug、小功能、暂不修改及项目规则遵守的效果仍须单独体验，不以注入成功代替业务验收 |
| macOS Seatbelt 与主目录启动提示 | 已有原生夹具、应用链路及 Mac 安装证据；用户实际模型任务验收独立。保留未覆盖平台与进程回收边界，见[Mac 交付](../archive/2026-11-03-macos-sandbox-extraction.md)及[启动诊断](../archive/2026-11-03-home-startup-diagnostic.md) |

以上各主题的来源、旧阶段限制、测试数量及安装指纹保存在[交付与排障记录](../archive/2026-11-05-recent-delivery-history.md)，不在当前页重复安装流水。根目录单文件规则的初版已被多来源发现替代；“usage 不持久化”“诊断尚未安装、需首次定位字段”等旧判断只在历史语境成立。

## Deferred

延期主题的内容、延期理由与重新启动条件统一见 [DEFERRED.md](../DEFERRED.md)；Skills 的明细见 [SKILLS_DEFERRED.md](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/SKILLS_DEFERRED.md)。满足启动条件只表示可以提议启动，不自动构成实施授权。

## Closed

2026-11-10用户确认Subagent只读协作界面Deferred完成，按本轮范围收口。实现及试用修正为`01862d0`、`401d147`，包含零子方隐藏、任务完成保留入口及运行中本地命令口径；证据见[验收记录](../archive/2026-11-10-subagent-collaboration-ui-delivery.md#用户验收与收口)，原计划已归档。多窗口/后台生命周期继续独立延期，不扩大为人工控制界面、所有平台或真实审批并发专项通过；主动压缩保持原待体验状态。

2026-11-10用户验证完整ID的resume入口通过，本专题收口。实现为`9707325`，保留`tui`别名且两种写法均只接收完整对话ID；现行语义见[接口契约](../contracts/INTERFACE_CONTRACT.md#user-and-operator-views)，测试/安装及体验证据见[验收记录](../archive/2026-11-10-resume-id-delivery.md#用户验收与收口)。原计划已归档，不从resume旧计划重开；后续专题按各自授权和当前状态推进。

2026-11-09用户确认本轮接入生命周期及去除“未连接”文字的调整通过。SDK清认证断开、Custom编辑/删除、服务隐藏/显示和主/子Agent按轮读取已收口；现行规则见[模型服务契约](../contracts/MODEL_SERVICE_CONTRACT.md#接入生命周期与按轮刷新)，操作见[接入指南](../guides/model-service-testing.md#接入管理与配置生效时机)，验证/安装和范围见[验收记录](../archive/2026-11-09-model-access-lifecycle-delivery.md#用户验收与收口)。原方案归档，不从旧切片重新启动；不扩大为其他厂商、真实模型质量、全平台或学习理解复核通过。

2026-11-06用户确认`951690c`申请摘要、滚动提示和空行修订通过，权限界面体验收口；此前命令策略也已确认通过。现行入口见[操作指南](../guides/permission-approval.md)、[命令能力](../capabilities/restricted-commands.md)和[TUI能力](../capabilities/tui-conversation.md)。验收范围、分批证据与保留边界见[收口记录](../archive/closed/2026-11-06-permission-approval-ui.md)，原计划/调查/交付归[权限历史包](../archive/permissions/README.md)。原生平台、reviewer质量/成本及原P5理解复核不从本次体验通过推断。

2026-11-05用户确认网络验证通过，按公开资料研究范围收口，见[网络与网页检索验收盘点](../archive/closed/2026-11-05-web-retrieval.md)。命令出网、搜索/正文/续读/定位/引用及内存/权限边界通过；现行规则和入口保留在[网页契约](../contracts/WEB_RETRIEVAL_CONTRACT.md)与[能力页](../capabilities/web-retrieval.md)。原计划/调研已归档，不再作为活动队列。随后登记的[服务增强](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络服务质量额度与来源完整性增强)、[专项验证](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络跨平台跨模型与异常专项验证)及[能力扩展](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络后续能力扩展)是未来候选，不取消本次验收，也不认定为原交付欠项。

已关闭事项的收口摘要与证据入口见 [archive/closed/README.md](../archive/closed/README.md)；历史记录按 [Archive](../archive/README.md) 追溯，不据此重新开启工作。技术交付与用户验收分别记录，本次整理不将上表待验收事项转为 Closed。

实验来源见 [PRACTICE_PLAN](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/PRACTICE_PLAN.md)。新主题须由用户明确选择后进入 Active。
