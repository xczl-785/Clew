# Current Status

本文只拥有当前阶段、活动切片、推荐动作和门禁；延期主题及重新启动条件见[Deferred](DEFERRED.md)。稳定规则见[行为契约](contracts/BEHAVIOR_CONTRACT.md)，当前能力见[能力索引](capabilities/README.md)，交付经过及原始验证记录见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `World State phased implementation planning` |
| Active | 用户已接受追加式World State整体方案，要求首阶段处理脏基线，完成后登记Deferred及启动条件并安装直接替换，再由用户验收；渐进计划已制定，尚未改生产代码 |
| Recommended action | 按[实施计划](practice/world-state-plan.md)第一阶段核对工作区与语义基线、验证入口及旧路径继任关系，再连续推进状态接纳、完整生命周期和交付；Skills随后接入 |
| Delivery constraint | World State不接管Agent/History所有权，不改变权限来源；CBA既有持久fail-stop和Step重试快照保持。Skills监控/包发现不混入机制阶段；网络仍已收口 |
| Open verification | 网络无本轮验收阻塞；服务质量/额度/完整性、跨环境专项验证和后续能力扩展已分别登记为[新Deferred](DEFERRED.md#网络服务质量额度与来源完整性增强)，未启动。用量重启显示及此前待验收边界仍独立存在 |

## Active

### World State机制优先（2026-11-05）

用户最新决定覆盖原先以S22-D包裹全链路的推进顺序：先独立梳理并推进World State机制，Skills本身随后接入。问题简述、CBA现状及参考证据见[机制核对](research/2026-11-05-world-state-mechanism.md)。两位subagent已分别完成Codex和DSH只读核对；参考仓测试未运行。用户已接受追加式更新及缓存前缀方案，[渐进实施计划](practice/world-state-plan.md)规定脏基线、架构继任、阶段验证、直接替换和Deferred落点。当前完成计划文档及一次聚焦旧路径审查，未改生产代码，未重跑代码测试；计划制定不代表实现或验收完成。

### 对话用量持久化与重启恢复（2026-11-05）

实现提交为 `cab24a5`。计量元数据及失败顺序归[持久契约](contracts/PERSISTENCE_CONTRACT.md)，统计入口与范围归[模型服务能力](capabilities/model-services.md)。本轮核心 usage 23 项、库 332 项、应用 622 项（17 项既有忽略）及恢复/压缩/原生 Responses/子方恢复 58 项通过；本地化 7 项及格式、差异检查通过。应用与安装产物 SHA-256 一致，完整记录见[交付与排障记录](archive/2026-11-05-recent-delivery-history.md#对话用量持久化与重启恢复2026-11-05)。这些是当时的验证结果，本次文档治理未重跑代码测试。

验证限制：额外 CLI 检查 9 通过、4 失败；沙箱日志不可写及启动保护旧文案断言在修改前安装版亦可复现，本轮未修复这些既有问题。该用量交付未自动调用真实模型。独立待验收为同一对话检查/usage、重启及追加请求累计；旧头缺少计量声明时应显示历史不完整，不应显示补回旧用量。

### 前序交付仍保留的验收边界

以下均已有技术交付，不作为再次实施的队列；没有记录用户确认的部分继续保持未验收。发现新问题时按对应实现与新日志处理，不回退到旧排障步骤。

| 主题 | 当前证据与待验证范围 |
| --- | --- |
| 模型选择器与自动预算 | `0f7cb90`、`04871e4` 已实现并随后安装；用户重启检查简繁英、宽窄窗口及 F6 采用/应用流程。旧 profile 不凭猜测迁移，目录刷新与运行快照应用分开 |
| Responses 原生思考与 Custom 档位 | `223ae9f`、`1a5d1fe`、`76d732b` 已交付；公共诊断与 done 密文权威来源修复已安装，用户曾反馈暂未再报错，仍需实际 Provider 继续验证。旧未知事件及 SIWC 服务端根因继续见 [Deferred](DEFERRED.md#gpt账号偶发responses未知事件拒绝)，不认定全部同因或全部关闭 |
| 缓存显示与 Skill 固定前缀 | `09b2df6` 已安装；用户后续样本 31 请求、累计命中 94.7%、最近 87.2%，仅代表该测试链路。OpenAI API 多轮、其他接入及目录变化场景未据此统一验收；完整 Skills 同步仍归 [S22-D](SKILLS_DEFERRED.md#s22-dskills环境同步全盘核对与改造) |
| 编码默认行为与项目规则 | `8734a39`、`d70f6f1` 已交付并安装，确定性接线/容量/恢复回归通过；真实模型对小 bug、小功能、暂不修改及项目规则遵守的效果仍须单独体验，不以注入成功代替业务验收 |
| macOS Seatbelt 与主目录启动提示 | 已有原生夹具、应用链路及 Mac 安装证据；用户实际模型任务验收独立。保留未覆盖平台与进程回收边界，见[Mac 交付](archive/2026-11-03-macos-sandbox-extraction.md)及[启动诊断](archive/2026-11-03-home-startup-diagnostic.md) |

以上各主题的来源、旧阶段限制、测试数量及安装指纹保存在[交付与排障记录](archive/2026-11-05-recent-delivery-history.md)，不在当前页重复安装流水。根目录单文件规则的初版已被多来源发现替代；“usage 不持久化”“诊断尚未安装、需首次定位字段”等旧判断只在历史语境成立。

## Deferred

延期主题的内容、延期理由与重新启动条件统一见 [DEFERRED.md](DEFERRED.md)；Skills 的明细见 [SKILLS_DEFERRED.md](SKILLS_DEFERRED.md)。满足启动条件只表示可以提议启动，不自动构成实施授权。

## Closed

2026-11-05用户确认网络验证通过，按公开资料研究范围收口，见[网络与网页检索验收盘点](archive/closed/2026-11-05-web-retrieval.md)。命令出网、搜索/正文/续读/定位/引用及内存/权限边界通过；现行规则和入口保留在[网页契约](contracts/WEB_RETRIEVAL_CONTRACT.md)与[能力页](capabilities/web-retrieval.md)。原计划/调研已归档，不再作为活动队列。随后登记的[服务增强](DEFERRED.md#网络服务质量额度与来源完整性增强)、[专项验证](DEFERRED.md#网络跨平台跨模型与异常专项验证)及[能力扩展](DEFERRED.md#网络后续能力扩展)是未来候选，不取消本次验收，也不认定为原交付欠项。

已关闭事项的收口摘要与证据入口见 [archive/closed/README.md](archive/closed/README.md)；历史记录按 [Archive](archive/README.md) 追溯，不据此重新开启工作。技术交付与用户验收分别记录，本次整理不将上表待验收事项转为 Closed。

实验来源见 [PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由用户明确选择后进入 Active。
