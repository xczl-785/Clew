# 实验完成后的文档治理（2026-09-14）

状态 closed。本轮依据用户明确的完成结论、docs-governance / document-purpose、项目规则及已归档证据，整理最终阅读路径；不改变行为契约，不发起新实验。消费者为使用者和接手者，入口、职责和证据完整性核验完成后保留为治理追溯。此前治理台账原字节见 [2026-09-11 快照](history/governance-completed-3903ad0.md.txt)。

## 扫描边界与阅读职责

覆盖根 README/AGENTS、docs 全部 Markdown、configs/README、scripts/README；递归枚举 evidence 三个 M3 包及根部 Fake trace，读取各包说明、核对清单。history 全部子树由其 README 明确为原文追溯，不解释快照中的旧待办。target、.lab 和个人配置是生成物，不是文档权威；本轮不重新运行实验。外部只检查已引用本地目标的存在，不展开或写入兄弟工程/ Codex 学习账本，也不重新验证在线来源。

阅读顺序为工程 AGENTS/README → STATUS → 任务相关所有者：DESIGN 管机制，CONFIGURATION/CUSTOM_SCENARIOS 管使用，EXPERIMENTS 管证据。M2_CLOSEOUT、研究和源码参考不决定活动任务。docs/README 仅路由；configs/scripts 保留为可复用工具，不因可运行而成为待办。

## 主题闭环

| 主题 | Bucket | 状态 | 处理 |
| --- | --- | --- | --- |
| STATUS 完成结论夹杂接手日志、旧下一动作 | auto-fix | fixed-now | 按已接受完成事实整理为最终状态、理解复核和边界；原内容保存快照 |
| EXPERIMENTS 混合 52/62/66 项历史计数和未运行叙述 | auto-fix | fixed-now | 最终索引分真实观察、66 项 Fake 测试、源码静态证据；历史原文保留 |
| docs 导航仍将 M2 输入及状态列为活动流程 | auto-fix | fixed-now | 退出条件已发生，改为完成资产；可复用配置/脚本单独路由 |
| readiness 成功说明误称非管理员，失败包仍要求运行 | auto-fix | fixed-now | 按实际缺失的 admin 字段纠正，关闭交接并指向最终观察；原始数据不改 |
| M2/研究/旧治理含旧计划但有追溯价值 | safe-isolation | safe-isolated | 保留正文与明确的结束角色；旧治理转为快照，新台账记录完成后职责 |
| 归档日志被通用忽略规则排除，换行转换会破坏哈希 | auto-fix | fixed-now | 仅纳入三份明确归档日志；evidence 使用 -text 保持原字节，核对 Git blob 与 27 项清单 |
| 源码参考、配置说明、机制说明可能被当作未完任务 | safe-isolation | safe-isolated | 已有职责与研究关闭声明保留，导航明确按需参考，不扩展研究 |
| 外部学习账本未同步 | safe-isolation | deferred-with-condition | 本地 STATUS 权威已由项目规则确定；仅在用户另行授权跨仓同步并核对外部入口后处理，不阻塞完成 |
| 生成物、旧快照和原始证据的扫描深度 | safe-isolation | safe-isolated | 生成物排除当前入口；历史逐子树声明追溯边界，原始证据按包/清单核验，不重写或删除 |

没有待裁决的文档权威冲突；不删除独有用户表达、研究或原始证据。safe-isolated 是已落地处置，仅在用户为资产指定新用途时重新评估。

## 完成后的过程职责

| 资产 | 来源与状态 | 消费者、退出条件及保留方式 |
| --- | --- | --- |
| STATUS | 用户决定、机制与证据；closed | 接手者确认完成边界；工程验证、观察和理解复核均完成，保留最终状态 |
| EXPERIMENTS/evidence | 测试和原始运行；closed | 读者复核结论；观察归档结束后保留分类索引和原始字节 |
| M2_CLOSEOUT | M2 验证和当时 M3 计划；closed | M3 接手已结束且结果写回，保留阶段参考 |
| RETRY_ARCHITECTURE_RESEARCH | 原研究与已接受取舍；closed | DESIGN/EXPERIMENTS 已吸收选定内容，未选建议不成为待办 |
| REVIEW、GOVERNANCE、history | 对应治理、阶段原文；closed | 仅追溯，不作为新的行为契约或执行门槛 |

验证：本地 Markdown 链接及标题片段、Git 空白检查、归档 SHA-256、快照原字节和提交中的证据覆盖。纯文档治理不重新运行 Rust 或真实沙箱；结果以本次实际检查为准。

实际检查：21 份 Markdown、184 个本地链接及标题片段，0 错误；27 项归档 SHA-256 全部匹配。三个新快照保留治理前工作区字节，与 3903ad0 内容一致（Git 换行规范化差异单独区分）。
