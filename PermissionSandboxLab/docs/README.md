# 文档导航与职责

安全阅读顺序：工程 [AGENTS](../AGENTS.md) 与 [README](../README.md) → [STATUS](STATUS.md) → 当前任务所需文档。协作规则归工作区 [WORKFLOW](../../WORKFLOW.md)，本页仅路由，不建立另一份计划。

| 文档/子树 | 当前角色 | 使用方式 |
| --- | --- | --- |
| STATUS | current-active-asset，阶段控制 | 只在此决定阶段及下一动作 |
| DESIGN | global-asset，当前运行机制 | 解释已经实现的行为及限制 |
| CONFIGURATION、CUSTOM_SCENARIOS | global-asset，使用与验证方法 | 按需读取，不是验收门槛 |
| EXPERIMENTS | current-active-asset，验证索引 | 区分当前总数、历史验证与真实观察 |
| M2_CLOSEOUT | current-active-asset，M3 接手输入 | 阶段证据、观察步骤及退出条件；不归档此活动输入 |
| CODEX_AUTHORIZATION、CODEX_PERSISTENT_RULES、CODEX_EXECUTION_RETRY | global-asset，固定版本源码参考 | 静态证据与差异，不从建议段恢复任务；未运行上游测试 |
| RETRY_ARCHITECTURE_RESEARCH | ended-lifecycle-asset，已吸收研究 | 保留来源和决策过程；实际行为以 DESIGN 为准 |
| REVIEW、GOVERNANCE | ended-lifecycle-asset，已结束治理记录 | 只用于治理追溯，不是待办清单 |
| evidence/ | 验证证据子树 | 由 EXPERIMENTS 逐项索引；原始输出不是执行指令，不改写历史输出 |
| history/ | ended-lifecycle-asset，追溯子树 | 入口为 history/README；.md.txt 原文不作为当前链接或任务解析 |
| ../configs/ | current-active-asset，可运行输入 | 入口为 configs/README；配置参数归 CONFIGURATION |

src/tests 是机制与测试证据，不另设文档权威；target、.lab 与忽略的个人配置是生成物/运行数据，不进入当前文档入口。外部 Codex 契约仅作来源，项目规则已经明确：工程当前状态以本地 STATUS 为准。

过程文档的具体状态、来源、消费者和退出条件见各文档开头或 [治理台账](GOVERNANCE.md)。
