# Current Status

本文只拥有当前阶段、活动切片、推荐动作和门禁；延期主题及重新启动条件见[Deferred](DEFERRED.md)。稳定规则见[行为契约](contracts/BEHAVIOR_CONTRACT.md)，当前能力见[能力索引](capabilities/README.md)，交付经过及原始验证记录见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `Approval summary refinement technically delivered; user verification pending` |
| Active | 结构化权限摘要、分区空行和显式滚动提示已实现；普通扩权技术信息收进详情，危险命令/风险仍默认可见，已构建替换安装版 |
| Recommended action | 重启体验工作区外写入申请，核对默认只显示实际范围与理由、d能查看原命令、长内容可滚动且不贴住决策；不重开已完成自动审批切片 |
| Delivery constraint | 摘要消费宿主已计算的实际额外权限，不猜脚本用途或把require_escalated请求一律宣称完整权限；未改授权或自动审批规则，真实终端体验待用户核验 |
| Open verification | 新自动审查的真实模型质量／成本、实际TUI体验与Mac无沙箱原生验证待补；前序Skills／World State／用量等独立验证限制继续保留 |

## Active

### 权限界面改造（2026-11-06）

用户在fcb9a42实测后提供长脚本/长身份/额外写入申请截图，确认进一步压缩摘要并反馈正文遮挡、希望增加空行。该人工申请页修订已技术交付：实际写入/网络/非沙箱范围与独立危险原因同源于宿主执行准备，摘要隐藏普通扩权脚本、身份与JSON；危险命令（含同时扩权）仍显示命令/风险，完整原文进详情。分区空行在正常尺寸保留，小窗先保决策，长正文有滚动提示。权限UI31项、全应用671项、库460项、Registry集成4项通过，导出另1项显式通过；10组实际缓冲已更新并查看宽/窄申请插图，一次独立复核通过，已构建替换安装版。详情见[反馈修正证据](archive/2026-11-06-permission-ui-delivery.md#用户反馈修正资源摘要与分区空行)。此次未重做已完成选档、Auto非模态或策略拒绝机制，未调用真实模型。

用户已确认命令策略实测通过，随后确认基于现有主界面和TUI样式的修订H5，并授权按项推进。第一项在d9874ca完成并推送/安装：紧凑选档、Full确认及人工审批摘要/详情，8组真实缓冲与独立复核/跟进通过。后续已完成Auto退出模态层、工具节点临时审查状态及基于receipt的拒绝/失败/超时/策略禁止标签；Ask/转人工继续保留前台归属，普通Esc不因后台审查误拦或误停子方。最终权限UI28项、活动11项、全应用668项、本地化8项及Forbidden真实Agent集成1项通过，20条件忽略中导出已单独运行；一次行为复核通过并构建替换最终安装版。完整范围见[计划](practice/permission-ui-plan.md)，证据见[分项交付](archive/2026-11-06-permission-ui-delivery.md)。真实终端体验待用户核验，不扩大为真实reviewer质量或Mac覆盖。

### 命令执行策略用户验收通过（2026-11-06）

用户确认计划与Full危险拒绝语义后，按P1–P4连续完成：明确三态准入、实际shell有限危险分析、普通沙箱直跑及整链路收口。P1提交6458bcf；当前已完成两次轻量复核并修正三个PS解析边界。库460项、应用658项通过（19项条件忽略）；新增命令集成4项、既有审批集成5项、权限边界4项通过，另显式执行两个Windows原生夹具通过。新依赖触发的本地化参数顺序问题在生成器源头修正，完整回归通过。本地安装版已替换，证据与保留限制归[交付记录](archive/2026-11-06-command-execution-policy-delivery.md)，现行行为归[权限契约](contracts/PERMISSION_EXECUTION_CONTRACT.md)，已实现入口见[命令能力](capabilities/restricted-commands.md)。原五条白名单职责已移除，不扩成规则配置平台；持久DSL／prefix等仍Deferred。用户已明确确认本轮测试通过；真实reviewer质量／成本与Mac原生覆盖仍仅以实际证据为准。

### 进程临时权限默认（2026-11-06）

用户已确认：通过`/permissions`主动选档成功（含空白页）更新独立进程临时默认；已有Thread先持久保存成功，失败则Thread模式及临时默认均不变。新建初值按空白显式选择→进程临时默认→全局，`/new`、`new_thread`和删除当前对话后的新建一致；切换／恢复／模型重建只读Thread自身档位，不更新临时默认；退出进程清空且不写全局，子方继续继承父方。当前正按[权限契约](contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)、[界面契约](contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)和[指南](guides/permission-approval.md)完成接线；应用658项通过（19项条件忽略）、三语资源7项通过，已覆盖临时默认跨新建／删除／模型选择与提交失败保留、恢复Ask不改临时Full、保存失败不更新临时，以及组合根仅Create应用初值且Saved侧文件不变。宿主TuiPreferences独立内存字段共享给活动界面，不把视图备份或Thread恢复当临时来源；已构建安装，证据归[交付记录](archive/2026-11-06-permission-approval-delivery.md#进程临时默认交付)。原Deferred入口已转入当前切片，全局设置入口仍保留[延期](DEFERRED.md#全局权限初值的设置入口)。

### Thread权限归属与持久恢复交付（2026-11-06）

用户已授权快速推进新的明确范围：权限模式随Thread的独立`.permissions.json`元数据保存／恢复，全局`permissions.mode`只提供新建初值，`/permissions`不再写全局；当时空白页选择只用于待开始的这一个对话，现由上方进程临时默认决定扩展。JSONL schema及只读解析保留，缺少有效权限元数据的旧根Thread不允许执行恢复，不自动补ask或迁移。父子共享根Thread的持久owner；子方恢复继承父当时模式。现行目标分别归[权限契约](contracts/PERMISSION_EXECUTION_CONTRACT.md)、[持久契约](contracts/PERSISTENCE_CONTRACT.md#thread权限模式)及[界面契约](contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)；操作见[指南](guides/permission-approval.md)。本轮库450项及应用654项通过（19项条件忽略），包括空白和当前对话选择不写全局、保存失败保持mode／version、模式跨重开不受全局改动影响、另一新对话仍读默认、旧根Thread拒绝及旁路元数据清理。两处既有历史投影测试夹具补齐了新元数据，没有生产兼容回退；格式和差异检查通过。交付详情归[交付记录](archive/2026-11-06-permission-approval-delivery.md#thread权限归属修正)。同进程运行默认值随后已获明确授权，现转入上方活动切片；全局设置入口继续延期。

此前空白入口遗漏已从真实初始化路径修复，当时应用651项及三语7项通过并本地替换；这些是权限持久化改造前的证据，不替代本轮验证。[Codex默认值核对](research/2026-11-06-permission-defaults.md)保留来源与旧实现差异，当前行为以以上新决定为准。

用户确认[渐进计划](practice/permission-approval-plan.md)后按P0–P5技术范围连续实施，三档、动作准入／最终门禁、父子缓存隔离、独立只读reviewer及实时／恢复receipt已接。库全量443项及后续审批／工具定向23／28项通过，应用647项通过（19项条件忽略）；新增真实Full Access及获批MXC仍保留deny的隔离验证通过。日常脚本构建安装完成，主程序／helper指纹一致。来源、实际Codex裁剪、两次复核修正和完整证据见[交付记录](archive/2026-11-06-permission-approval-delivery.md)。P5用户体验、理解复核与Mac原生仍未确认，不提前关闭专题；范围外增强继续见[Deferred](DEFERRED.md#三级权限审批的范围外增强)。

### Skills已验收收口（2026-11-05）

用户明确确认Skills部分通过，S14/S22-D关闭。新会话首次预检顺序缺口已在`ffe0c98`修复、推送并替换；随后两轮人工对话确认显式正文送达与skill_catalog分区追加。证据、缓存指标和实测限制见[交付及验收记录](archive/2026-11-05-skills-sync-delivery.md#用户验收与收口)，不再从旧计划启动。尚余七项增强及条件见[Skills Deferred](SKILLS_DEFERRED.md)。

### World State机制优先（2026-11-05）

用户最新决定覆盖原先以S22-D包裹全链路的推进顺序：先独立梳理并推进World State机制，Skills本身随后接入。参考见[机制核对](research/2026-11-05-world-state-mechanism.md)，原[渐进实施计划](practice/world-state-plan.md)及[交付验证记录](archive/2026-11-05-world-state-delivery.md)保留基线与执行证据；参考仓测试未运行。现行行为归[World State契约](contracts/WORLD_STATE_CONTRACT.md)。World State原首轮环境分区只含绑定工作区与平台，权限及能力说明已迁移；随后Skills已接入，项目规则仍沿原投影。文档已登记字段级更新、持久存储优化及各自启动条件，S22-D随后已单独验收关闭，S23和项目规则后续仍保留。

技术实现为`b021b12`，当时的验证和安装指纹见交付记录；后续Skills已在其上接入，后续安装与Skills验收见交付记录。Skills已明确验收；World State独立专题未收到单独验收结论，不将本次Skills确认扩大到其全部边界。

### 对话用量持久化与重启恢复（2026-11-05）

实现提交为 `cab24a5`。计量元数据及失败顺序归[持久契约](contracts/PERSISTENCE_CONTRACT.md)，统计入口与范围归[模型服务能力](capabilities/model-services.md)。本轮核心 usage 23 项、库 332 项、应用 622 项（17 项既有忽略）及恢复/压缩/原生 Responses/子方恢复 58 项通过；本地化 7 项及格式、差异检查通过。应用与安装产物 SHA-256 一致，完整记录见[交付与排障记录](archive/2026-11-05-recent-delivery-history.md#对话用量持久化与重启恢复2026-11-05)。这些是当时的验证结果，本次文档治理未重跑代码测试。

验证限制：额外 CLI 检查 9 通过、4 失败；沙箱日志不可写及启动保护旧文案断言在修改前安装版亦可复现，本轮未修复这些既有问题。该用量交付未自动调用真实模型。独立待验收为同一对话检查/usage、重启及追加请求累计；旧头缺少计量声明时应显示历史不完整，不应显示补回旧用量。

### 前序交付仍保留的验收边界

以下均已有技术交付，不作为再次实施的队列；没有记录用户确认的部分继续保持未验收。发现新问题时按对应实现与新日志处理，不回退到旧排障步骤。

| 主题 | 当前证据与待验证范围 |
| --- | --- |
| 模型选择器与自动预算 | `0f7cb90`、`04871e4` 已实现并随后安装；用户重启检查简繁英、宽窄窗口及 F6 采用/应用流程。旧 profile 不凭猜测迁移，目录刷新与运行快照应用分开 |
| Responses 原生思考与 Custom 档位 | `223ae9f`、`1a5d1fe`、`76d732b` 已交付；公共诊断与 done 密文权威来源修复已安装，用户曾反馈暂未再报错，仍需实际 Provider 继续验证。旧未知事件及 SIWC 服务端根因继续见 [Deferred](DEFERRED.md#gpt账号偶发responses未知事件拒绝)，不认定全部同因或全部关闭 |
| 缓存显示与 Skill 固定前缀 | `09b2df6` 已安装；用户后续样本 31 请求、累计命中 94.7%、最近 87.2%，仅代表该测试链路。OpenAI API 多轮、其他接入及目录变化场景未据此统一验收；完整Skills同步已随S22-D单独验收；不据此承诺所有接入的缓存收益 |
| 编码默认行为与项目规则 | `8734a39`、`d70f6f1` 已交付并安装，确定性接线/容量/恢复回归通过；真实模型对小 bug、小功能、暂不修改及项目规则遵守的效果仍须单独体验，不以注入成功代替业务验收 |
| macOS Seatbelt 与主目录启动提示 | 已有原生夹具、应用链路及 Mac 安装证据；用户实际模型任务验收独立。保留未覆盖平台与进程回收边界，见[Mac 交付](archive/2026-11-03-macos-sandbox-extraction.md)及[启动诊断](archive/2026-11-03-home-startup-diagnostic.md) |

以上各主题的来源、旧阶段限制、测试数量及安装指纹保存在[交付与排障记录](archive/2026-11-05-recent-delivery-history.md)，不在当前页重复安装流水。根目录单文件规则的初版已被多来源发现替代；“usage 不持久化”“诊断尚未安装、需首次定位字段”等旧判断只在历史语境成立。

## Deferred

延期主题的内容、延期理由与重新启动条件统一见 [DEFERRED.md](DEFERRED.md)；Skills 的明细见 [SKILLS_DEFERRED.md](SKILLS_DEFERRED.md)。满足启动条件只表示可以提议启动，不自动构成实施授权。

## Closed

2026-11-05用户确认网络验证通过，按公开资料研究范围收口，见[网络与网页检索验收盘点](archive/closed/2026-11-05-web-retrieval.md)。命令出网、搜索/正文/续读/定位/引用及内存/权限边界通过；现行规则和入口保留在[网页契约](contracts/WEB_RETRIEVAL_CONTRACT.md)与[能力页](capabilities/web-retrieval.md)。原计划/调研已归档，不再作为活动队列。随后登记的[服务增强](DEFERRED.md#网络服务质量额度与来源完整性增强)、[专项验证](DEFERRED.md#网络跨平台跨模型与异常专项验证)及[能力扩展](DEFERRED.md#网络后续能力扩展)是未来候选，不取消本次验收，也不认定为原交付欠项。

已关闭事项的收口摘要与证据入口见 [archive/closed/README.md](archive/closed/README.md)；历史记录按 [Archive](archive/README.md) 追溯，不据此重新开启工作。技术交付与用户验收分别记录，本次整理不将上表待验收事项转为 Closed。

实验来源见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由用户明确选择后进入 Active。
