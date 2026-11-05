# Current Status

本文只拥有当前阶段、活动切片、推荐动作和门禁；延期主题及重新启动条件见[Deferred](DEFERRED.md)。稳定规则见[行为契约](contracts/BEHAVIOR_CONTRACT.md)，当前能力见[能力索引](capabilities/README.md)，交付经过及原始验证记录见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `Skills S22-D delivered; user acceptance pending` |
| Active | S22-D技术闭环与Windows日常替换完成，实现65f0d4d已推送；离线/原生文件监控/有界真实模型通过，用户体验及机制复核待验收，未记Closed。World State原交付体验仍可一并复核 |
| Recommended action | 用户重启CBA，体验/skills refresh与管理r、文件变化后下一安全Step目录更新、压缩/重开及子方；按[交付记录](archive/2026-11-05-skills-sync-delivery.md)集中反馈。S30/S31及S23等不自动启动 |
| Delivery constraint | 复用已交付World State，保持权限、正文按需重读、显式失败停止、同名身份及固定Step重试；S18/S23/S24-D/S25/S27和项目规则热刷新不随本专题自动启动。网络仍已收口 |
| Open verification | 离线60目标1341通过、1项既有启动文案断言失败、34忽略；四轮gpt-6.1-sol目录探针正确，但cache read/write均0，不承诺命中率改善。实际长任务、长对话缓存与跨平台原生监控仍待体验/专项；前序用量和网络保留边界不随本轮关闭 |

## Active

### Skills环境同步S22-D（2026-11-05）

验收反馈已定位新会话首条消息在首次Skill扫描前重复预检的顺序缺口，修正自动首条/队列等待首次扫描结果；真实不完整仍停止提交，详情及验证见[交付记录](archive/2026-11-05-skills-sync-delivery.md#验收反馈新会话首条skill提交被过早预检)。整体继续待用户验收。

用户在World State推送完成后明确要求开始Skills；该指令授权进入本专题，不将World State尚未反馈的体验验收记为通过，也不再把它作为启动调查的等待门槛。范围承接[原S22-D七项](SKILLS_DEFERRED.md#s22-dskills环境同步全盘核对与改造)，固定证据、适用判断、完整行为与阶段建议见[调查及草案](research/2026-11-05-skills-sync.md)。用户已接受完整方案并授权连续实施。[渐进计划](practice/skills-sync-plan.md)固定所有权与阶段；源码、监控及UI已接线，阶段回归和聚焦复核结果见[交付记录](archive/2026-11-05-skills-sync-delivery.md)。离线扩大回归、四轮真实模型及日常安装已完成；实现提交`65f0d4d`，安装与构建SHA-256一致为`061712c165275b3e20bf6374ee772c098ceca9038b40a6389bb0116fde111e73`。字段级目录diff/存储优化继续归已有World State Deferred，按根接纳及非原生持续观察分别归S30/S31。参考仓测试未运行；当前只技术交付，用户尚未验收。

### World State机制优先（2026-11-05）

用户最新决定覆盖原先以S22-D包裹全链路的推进顺序：先独立梳理并推进World State机制，Skills本身随后接入。参考见[机制核对](research/2026-11-05-world-state-mechanism.md)，原[渐进实施计划](practice/world-state-plan.md)及[交付验证记录](archive/2026-11-05-world-state-delivery.md)保留基线与执行证据；参考仓测试未运行。现行行为归[World State契约](contracts/WORLD_STATE_CONTRACT.md)。World State原首轮环境分区只含绑定工作区与平台，权限及能力说明已迁移；随后Skills已接入，项目规则仍沿原投影。文档已登记字段级更新、持久存储优化及各自启动条件，S22-D、S23和项目规则后续不随本轮关闭。

技术实现为`b021b12`，当时的验证和安装指纹见交付记录；后续Skills已在其上接入，当前安装版本以上方S22-D记录为准。World State与Skills用户尚未明确验收，不能以实现或推送完成代替Closed。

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
