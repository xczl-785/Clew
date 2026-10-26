# Skills 接入技术交付记录

日期：2026-10-26。这是本轮实现和验证快照；当前动作与待确认事项见 [STATUS](../STATUS.md)，行为以 [Skills 契约](../contracts/SKILLS_CONTRACT.md) 为准。

## 结果和范围

M1 的本地包基础层提交为 `6574278`。本轮连续实现 M2–M4：三类默认来源与额外配置；文本 mention/身份选择；显式整组读取及失败停采样；自主读取的真实 Call/Output；刷新、请求快照和最新正文；有界使用清单及持久 checkpoint；恢复后的当前可用性核对；子方 all/none 的来源背景；首次提问前可用的 `/skills`、策略控制和 Queue/Steer 元信息。

实现提交为 `e2de8d9`。日常安装使用 `scripts/dev-install.ps1 -NoPathUpdate`，debug 构建成功并更新本机程序；安装文件与 `target/dev-install` 对应构建产物 SHA-256 一致。未修改 PATH，未推送外部 Git 仓库。

方法正文仍是普通方法上下文，不获得系统权限；读包不授予脚本执行、安装或写入。重复历史不作为当前加载权限。显式授权限当前 live Turn，涵盖其 Steer 和压缩；重启不会恢复旧执行现场，新 Turn 的仅显式包要求重新选择。

SkillsSession 持有可重建目录与当前授权；Agent 决定接纳与请求时点；监督执行器运行阻塞读取，取消后不交付迟到结果；History/Thread store 保存已接纳事实。压缩保留元信息而不固定正文；后续读取获得现在的文件。管理命令直接压缩时仅保留 Unverified 线索，运行时再按当前目录核验。

## 验证证据

- `cargo test --offline -- --test-threads=1`：**947 passed、0 failed、16 ignored**。该命令在独立临时 LOCALAPPDATA 下运行，不使用用户应用状态。忽略项目包含已有平台/真实请求/性能测试以及本轮新增的显式真实模型对照；没有用离线测试冒充真实模型效果。
- `cargo fmt --package codebase-agent -- --config skip_children=true --check`：通过。
- `cargo clippy --offline --lib --bin codebase-agent`：完成；新增 Skills 代码无告警。仍有库 6 项、应用 24 项现有告警，不声明严格 `-D warnings` 通过，不扩展为全工程清理。
- 关键定向用例：32 项 Skills 单元、8 项运行时、3 项真实 Agent 自动压缩、5 项新增持久化及 Chat/Responses 请求捕获。应用完整单元测试 491 项通过、14 项忽略，属于上述总数的子集。

全量过程中修复了无 Skill 历史也写新 checkpoint 的兼容性回归，并保留原生 Responses 的已有新上下文语义。新增恢复测试先失败再通过：读 V1、压缩、删除包、重启后，请求不再携带该可重用线索，原日志仍保存 V1。

初始全量 CLI 测试因沙箱无法写默认日志目录出现 3 项失败，改用临时应用数据根后这些测试通过。并行全量还暴露既有 `steer_runtime_edges` 的时间戳临时目录碰撞风险（ThreadAlreadyActive）；本轮最终全量采用串行执行，未借机改造既有测试基础设施。新增 Skills fixture 使用原子序号隔离同进程目录。串行通过不等于证明旧套件任意并行度下稳定。

## 轻量复核与 Codex 对照

按工作节奏在 M1/M2、M3/M4 集中复核，subagent 均为 gpt-6.1-sol、中等推理。实质修正包括整组正文的持久化前容量门禁、恢复草稿时保留结构化选择、空清单 checkpoint 兼容，以及恢复时失效清单投影。不存在新审批层或重复行为问答。

对照对象仍是 [已确认功能面清单](../architecture/skills-scope-comparison.md) 固定的 Codex `235e145d4b9136ebd5361480daa7f77dec4b399a`。本地保留包身份、显式/隐式策略、按需正文、调用事实等必要机制；采用专门读取工具代替 Shell 启发式识别；采用用户确认的使用线索和最新版重读，不绑定旧正文版本；使用明确刷新和普通 ToolSpec，不接入 watcher、完整 world state 或 AdditionalTools。七组 Deferred 未启动，详见 [SKILLS_DEFERRED](../SKILLS_DEFERRED.md)。

## 真实任务与验收边界

新增人工 `recovery-sample` 仓库与 `recovery-analysis` 方法包；方法仅包含分析步骤，不注入样本答案。显式测试 `skills_live_check::live_skills_recovery_comparison` 以同一模型、同一问题对照有/无 Skill 两组，单组最多 90 秒，无自动重试，不修改配置；只记录模型名、回答、工具名、成功读取数及受限失败状态，不记录凭据。

首次尝试被自动审批拒绝，要求明确数据和目的地授权，未发出模型请求。用户随后明确允许：现有 ChatGPT 登录的 gpt-6.1-sol、OpenAI `https://api.openai.com/v1/responses`、人工 fixture 与方法包、两组有界任务。授权后测试入口在请求前发现缺少账号目录；按正式应用的 `with_accounts_root(accounts_root(config_path))` 装配补齐后，执行成功。该修复仅在 `cfg(test)` 中，不影响已安装生产程序。

真实对照测试 **1 passed**，包含两个成功 Turn，总耗时 **121.69 秒**，各组均未触发 90 秒上限，配置前后字节相同。模型报告为 gpt-6.1-sol；[原始回答与工具记录](2026-10-26-skills-live-comparison.json)不包含凭据。

| 观察项 | 无 Skill | 有 Skill |
| --- | --- | --- |
| 核心事实 | 正确解释 Requested → execute → Acknowledged、远端结果不确定、恢复不重放 | 同样正确 |
| 代码证据 | 读取样本并引用对应行号，说明缺少底层实现 | 同样做到，并明确日志/远端/临时列表的责任 |
| 附加失败窗口 | 描述执行成功但确认未持久化的窗口 | 另指出 OutcomeUnknown 持久化后、返回列表前崩溃会让恢复通知丢失 |
| 工具调用 | find_files、read_file，共 2 次 | read_skill、find_files、read_file、list_files，共 4 次 |
| 成功接纳的方法身份数 | 0 | 1（显式加载后模型又调用 read_skill，同身份去重） |

人工核对附加窗口成立：`reopen` 先写终结标记，再加入本次返回列表；若期间崩溃，下次会因终结标记跳过。两组均未错误宣称恰好一次或自动续跑。有 Skill 回答本次更全面，但成本也更高；单次固定顺序样本没有控制模型随机性，不能证明稳定增益、因果效应或效率提升。此样本也不覆盖真实长任务压缩、自主匹配质量和真实子方协作效果，这些机制已有确定性证据，未冒充真实验收。

接手运行时先确认已有明确外发授权，再设置 `CODEBASE_AGENT_SKILLS_PROFILE` 为获准的现有 profile、`CODEBASE_AGENT_SKILLS_REPORT` 为受控输出文件，使用 `cargo test --offline --bin codebase-agent skills_live_check::live_skills_recovery_comparison -- --ignored --exact --nocapture`。本机未配置默认 profile，测试因此要求显式 profile；不得自行改写默认模型。`--offline` 仅限制 Cargo 下载，并不表示该显式测试没有模型网络请求。

技术验证、人工交互体验及学习理解复核分开记录。用户尚未确认体验和关键控制流理解；本记录不关闭整个实践。
