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

首次真实调用尚未执行：自动审批拒绝使用既有模型配置外发，要求明确数据和目的地授权。已向用户提出具体批准项：现有 ChatGPT 登录的 gpt-6.1-sol、OpenAI `https://api.openai.com/v1/responses`、人工 fixture 与方法包、两组有界任务。在获准前不改用其他模型或通道绕过。日常安装与该外发确认独立推进，最新安装/真实任务状态由 STATUS 维护。

接手运行时先确认已有明确外发授权，再设置 `CODEBASE_AGENT_SKILLS_PROFILE` 为获准的现有 profile、`CODEBASE_AGENT_SKILLS_REPORT` 为受控输出文件，使用 `cargo test --offline --bin codebase-agent skills_live_check::live_skills_recovery_comparison -- --ignored --exact --nocapture`。本机未配置默认 profile，测试因此要求显式 profile；不得自行改写默认模型。`--offline` 仅限制 Cargo 下载，并不表示该显式测试没有模型网络请求。

技术验证、人工交互体验及学习理解复核分开记录。用户尚未确认体验和关键控制流理解；本记录不关闭整个实践。
