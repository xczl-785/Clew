# Archive

本目录仅保存有明确截止点的历史事实与验证快照（traceback-only），不能据此选择当前动作、判断门禁或替代稳定契约。当前工作只看 [STATUS](../STATUS.md)，已实现能力看 [Capability Index](../capabilities/README.md)。

已关闭事项的收口摘要与证据入口见 [closed/](closed/README.md)；下表保存各阶段原始记录，二者都不用于判断当前状态。

| 材料 | 生命周期与用途 |
| --- | --- |
| [2026-12-02 状态快照](2026-12-02-status-snapshot.md) | 治理前的交付、安装、测试和用户确认记录 |
| [2026-11-30 CBA 本机 stdio 传输](2026-11-30-cba-stdio-transport-delivery.md) | 客户端背压、应答与事实、审批失败关闭的实际进程证据 |
| [本机 stdio 队列原计划](cba-stdio-queue-alignment.md) | 普通事件进入队列及物理写出的分界和原验证条件 |
| [2026-11-30 CBA 应用宿主和 TUI 重构](2026-11-30-cba-ui-separation-delivery.md) | 进程内端口、第二消费者、实际入口与平台验证限制 |
| [应用宿主与 TUI 分离原计划](cba-ui-separation-plan.md) | 桌面接入前的职责拆分、退出条件和回退边界 |
| [应用宿主分离固定版本对照](2026-11-30-cba-ui-separation.md) | 拆分前 CBA 与本机 Codex 的源码观察 |
| [模型存储与应用根历史计划](model-access-storage-plan.md) | 已实施并验收的S0–S4边界和OpenCode固定版本调研，现行操作归本地数据指南 |
| [2026-11-12 模型存储与应用根调整](2026-11-12-model-access-storage-delivery.md) | state/cache拆分、~/.cba根、维护脚本与Windows验证安装、保留数据搬迁及用户验收 |
| [Subagent协作界面原渐进计划](subagent-collaboration-ui-plan.md) | 已实施并验收的只读边界、职责和U1–U5切片依据，仅作追溯 |
| [2026-11-10 Subagent只读协作界面交付](2026-11-10-subagent-collaboration-ui-delivery.md) | 父级只读facade、提交水位、前景导航、原生验证与试用修正；用户确认Deferred完成及保留边界 |
| [2026-11-10 独立手动压缩交付](2026-11-10-manual-compaction-delivery.md) | S4–S5 CompactTask、持久分类、TUI队列接续、固定Codex差异及验证安装证据；用户体验独立 |
| [2026-11-10 会话任务结构交付](2026-11-10-session-task-structure-delivery.md) | S1–S3普通任务生命周期、活动输入与共享压缩阶段的实现和验证快照；后续手动压缩不包含在本记录范围 |
| [resume原启动合流与ID定位计划](resume-startup-plan.md) | 已实施并验收的目标、互斥矩阵、职责与旧逻辑处置；仅作追溯 |
| [2026-11-10 resume完整ID修正](2026-11-10-resume-id-delivery.md) | 用户纠正为ID、两种写法统一、跨工作区只读定位、路径入口退役、回归/安装及用户验收 |
| [2026-11-10 resume启动合流](2026-11-10-resume-startup-delivery.md) | 两种CLI入口、统一受管装配、目录外文件边界、定向回归和Windows安装指纹；用户体验独立 |
| [接入生命周期历史方案](model-access-lifecycle-plan.md) | 已实施并验收的决定依据、旧差距和L0–L3场景；现行规则归模型服务契约 |
| [2026-11-09 接入生命周期交付](2026-11-09-model-access-lifecycle-delivery.md) | 按轮配置/认证读取、SDK断开、Custom编辑/删除与隐藏；测试/安装、列表修订及本轮用户验收范围 |
| [2026-11-09 官方接入渐进交付](2026-11-09-provider-expansion-delivery.md) | 脏基线独立归档、DeepSeek/MiMo Responses、Go目录/会话上下文及分阶段验证证据；当前阶段看STATUS |
| [2026-11-09 规则发现与文件候选增强](2026-11-09-rule-discovery-and-file-search.md) | 用户接受根标记/fallback与@包含忽略项方案的范围、场景及交付验证 |
| [2026-11-09 Deferred核查](2026-11-09-deferred-review.md) | 全局权限设置启动决定、恢复详情候选的历史来源与移除理由，以及两项Codex只读调查入口 |
| [2026-11-06 权限与命令策略历史包](permissions/README.md) | 三份原计划、固定版本调查、三级权限/默认值/命令/UI分批交付与旧H5；验收与保留边界见[收口](closed/2026-11-06-permission-approval-ui.md) |
| [2026-11-05 Skills同步交付](2026-11-05-skills-sync-delivery.md) | S14/S22-D已验收收口；监控/目录World State、UI与生命周期、首条预检修复、离线/真实模型及两轮人工证据 |
| [2026-11-05 World State交付](2026-11-05-world-state-delivery.md) | 脏基线处置、追加式宿主状态、持久/压缩/恢复与子方验证、安装及保留边界；用户验收只看STATUS |
| [网页检索原计划与固定版本调研](web-retrieval/README.md) | 已验收专题的阶段方案和DeepSeek Harness/Codex/OpenCode实现比较，traceback-only；现行规则由网页契约拥有 |
| [2026-11-05 网页检索交付](2026-11-05-web-retrieval-delivery.md) | P1–P3内存阅读、MCP工具、权限/取消/三语、确定性及真实模型闭环、Windows安装与限制 |
| [2026-11-05 网页检索P0](2026-11-05-web-retrieval-p0.md) | 匿名Parallel真实协商、搜索、三类全文与失败样本；证明样本可用，不推广为所有网页完整或实时抓取 |
| [2026-11-03 至 2026-11-05 交付与排障](2026-11-05-recent-delivery-history.md) | 从 STATUS 完整迁出的 17 段经过、验证及安装指纹；较晚实现可替代早期判断，待验收事项仍归当前 STATUS |
| [008 原行为草案与计划](coding-integration-plan.md) | 2026-11-02 已收口实践的范围、M1–M4、保护边界与反例审查；当前编辑行为归契约 |
| [008 固定版本能力对照](coding-codex-comparison.md) | 当时的 Codex core/App 差异与范围选择，不是当前功能缺口清单 |
| [008 后续四项原方案](coding-followups-plan.md) | 删除/移动、长命令、审阅及多 Agent 编码的原组织与验收设计；剩余范围统一归 DEFERRED |
| [运行时栈修复前交接](runtime-stack-handoff.md) | 原崩溃证据、授权与现场材料位置；修复结果由 2026-11-02 交付记录承接，不再安排实施 |
| [对话呈现原方案](conversation-presentation-plan.md) | 已验收的 2026-10-23 设计与实施切片；现行呈现规则归界面契约及交互架构 |
| [TUI 间距原准备方案](tui-spacing-plan.md) | 首轮与第二轮确认范围及准备阶段限制；保留设计依据，不把旧“未改生产”当作当前状态 |
| [观察区退役原方案](observation-retirement.md) | 2026-10-27 公共输入反馈及 F2/F3/弹窗关闭的历史切片；后续快捷键变化另有记录 |
| [输入反馈归属探索](input-feedback-disposition.md) | 2026-10-27 实施前的本地调查、外部比较及被采纳方向；当前机制归交互架构 |
| [鼠标选择与复制调研](mouse-selection-copy-research.md)及[原文映射调查](mouse-selection-transcript-notes.md) | 固定旧版本源码与选型依据；维护中的数据流及责任仍在 architecture/mouse-selection-copy-plan |
| [国际化原系统方案](internationalization-plan.md) | 已实现设计基线及当时盘点/阶段安排；现行规则、语言质量与入口各有契约、规范和能力所有者 |
| [2026-11-03 主目录启动诊断](2026-11-03-home-startup-diagnostic.md) | HOME包含应用数据触发保护的复现、三语指引、项目启动与安装版PTY验证；目录边界保持 |
| [2026-11-03 Mac沙箱提取与接入](2026-11-03-macos-sandbox-extraction.md) | 固定Codex Seatbelt来源、独立模块/原生夹具/CBA接线、进程身份与别名修正、Mac安装及已复现基线失败；用户验收与Windows原生回归分开 |
| [2026-11-03 多Agent订单工具体验与收口](2026-11-03-multi-agent-coding-experience.md) | 安装版两子分工、空价格失败followup修正及22项集成通过；用户确认关键理解并关闭第4项，剩余Deferred归STATUS |
| [2026-11-03 多Agent编码集成验证](2026-11-03-multi-agent-coding-validation.md) | 真实父子编辑/来源、共享文件冲突、父MXC组合失败→修正→通过；ChildTools上下文修复，69项相关检查，真实模型体验待验 |
| [2026-11-03 长命令续接技术交付](2026-11-03-command-continuation-delivery.md) | 保留Exclusive、短观察/增量/停止、同Session跨Turn、Skills协调修正与原生125秒证据；stdin/PTY未交付 |
| [2026-11-03 Delete/Move技术交付](2026-11-03-delete-move-delivery.md) | 现成引擎接入、两端权限、同对象保护、真实删除锁部分结果、360项相关检查与安装；用户体验独立记录 |
| [2026-11-02 008回顾与收口](2026-11-02-coding-practice-closure.md) | 用户确认体验与机制理解，已完成范围、提交证据及未覆盖边界；四项Deferred重新拉回讨论，不自动实现 |
| [2026-11-02 008真实编码反馈](2026-11-02-coding-experience-feedback.md) | 真实案例、三项反馈定向验证及同Turn/跨Turn累计差异结果；阶段性未关闭描述最终由008收口记录接续 |
| [2026-11-02 SIWC服务端错误诊断](2026-11-02-siwc-service-error-diagnostics.md) | 服务端error误分类修正、安全code/type埋点、43项测试及安装；服务端根因及旧未知事件未关闭 |
| [2026-11-02 运行时栈修复](2026-11-02-runtime-stack-fix.md) | 入口局部剥离、Future/栈帧测量、预算、145项回归、日常debug安装及两种模型普通对话证据；不构成008验收 |
| [2026-11-02 008编码能力技术交付](2026-11-02-coding-integration-delivery.md) | 复用Patch、多文件、Turn差异、受控写入及回归/原生链路/安装证据；真实模型体验与理解复核未关闭 |
| [2026-11-02 009回顾与收口](2026-11-02-permission-practice-closure.md) | 完整机制、验证边界、文档治理与下一thread的008入口 |
| [2026-10-29 权限原提案](2026-10-29-permission-execution-proposal.md) | 固定版本Codex调查、原行为方案及范围取舍；不再作为开工指令 |
| [2026-10-29 权限原实施计划](2026-10-29-permission-implementation-plan.md) | P0–P3、A–E及旧专题组织快照；现行能力与下一步另有所有者 |
| [2026-11-02 权限生命周期验收](2026-11-02-permission-lifecycle-acceptance.md) | 旧会话快照、子方继承、新建/重开/重启恢复实测通过；宿主核验、配置恢复及夹具清理完成 |
| [2026-11-02 粘贴折叠](2026-11-02-paste-folding.md) | 篇幅分档、点击/键盘展开、原子编辑及提交全文；用户验收通过，返回009主线 |
| [2026-10-29 Ctrl+V 粘贴识别](2026-10-29-paste-burst.md) | Codex PasteBurst 复用、按键流误提交复现与分层接线；真实终端体验独立验收 |
| [2026-10-29 权限迁移与原生行为对照](2026-10-29-permission-migration-native-gap.md) | 四工具共享权限、缺失 readonly 的 CBA/Codex 原生对照及用户接受决定；不增加缺失路径转 deny |
| [2026-10-29 解析与截断修复](2026-10-29-parser-output-fix.md) | 延后用户脚本解析、UTF-8 截断尾部、写保护测试矩阵纠正；261 库测试及原生回归 |
| [2026-10-29 命令兼容修复](2026-10-29-command-compatibility-fix.md) | shell 准备独立分层、cwd/UTF-8、事实诊断；260 库测试及原生命令回归 |
| [2026-10-29 命令试用反馈定位](2026-10-29-command-feedback-diagnosis.md) | cwd 与中文错误编码原生复现、Codex 静态对照、退出/拒绝分类含义；仅定位未修复 |
| [2026-10-29 MXC 内置 crate 迁移](2026-10-29-mxc-workspace-integration.md) | 共享 workspace/锁、分开构建安装、许可更新和迁移后的真实命令复验 |
| [2026-10-29 权限执行基础闭环](2026-10-29-permission-execution-delivery.md) | P0–P3 实现、原生边界、1037 项整体回归、最终定向测试与安装；用户体验/理解待复核 |
| [2026-10-27 输入区状态与终端标题](2026-10-27-composer-status-title.md) | 移除顶部行、项目/模型/容量集中到输入区、会话终端标题；982项回归和安装 |
| [2026-10-27 快捷键与命令整理](2026-10-27-shortcuts-commands-delivery.md) | F4/F8/F7退役、Tab运行中排队、翻页保留、本地命令先识别；回归与安装完成 |
| [2026-10-27 TUI清理技术交付](2026-10-27-tui-cleanup-delivery.md) | 公共输入反馈、F2/F3整链退役、前台Esc归属；1001项离线回归与日常安装，用户体验待复核 |
| [2026-10-27 Skills 实践收口](2026-10-27-skills-practice-closure.md) | 用户结束实践、实现与独立 Deferred 推送、原状态／计划保留；[历史包](skills/README.md)承接调研、原方案与视觉样例 |
| [2026-10-27 文字拖尾扫光](2026-10-27-text-sweep-animation.md) | 独立逐字动效、Unicode／布局不变性、989 项回归与离线绘制成本测量 |
| [2026-10-27 公共消息生命周期](2026-10-27-shared-message-lifecycle.md) | 持续操作／状态载体、稳定身份、共享动效调度及 985 项回归；真实长操作业务入口未新增 |
| [2026-10-27 公共本地系统通知](2026-10-27-local-system-notifications.md) | 公共入口、历史显示与恢复边界；长操作原地更新单独延期 |
| [2026-10-27 Skill 展示元数据](2026-10-27-skills-display-metadata.md) | display_name/short_description 创建、使用与刷新，971 项回归；剩余 S24-D 保留 |
| [2026-10-26 Skills 输入交互](2026-10-26-skills-composer-delivery.md) | `$` 补全、原子引用与待发恢复、两次复核、967 项回归和本机安装；2026-10-27 用户确认测试通过 |
| [2026-10-26 Skills 接入](2026-10-26-skills-integration-delivery.md) | M2–M4 接线、947 项离线回归、轻量复核及两组获准的真实对照；用户体验/理解仍单独确认 |
| [2026-10-23 右键粘贴](2026-10-23-right-click-paste-delivery.md) | 共享后台读写、异步目标保护、离线回归；用户确认 `1465474` 通过并结束今日任务 |
| [2026-10-23 鼠标选择与复制](2026-10-23-selection-copy-delivery.md) | 输入、对话与只读详情复制，快照、后台剪贴板及边界修复；用户确认静默版本 `28d0980` 通过 |
| [2026-10-23 评审修复与F6退役](2026-10-23-tui-review-fixes-and-f6-retirement.md) | 历史耗时锚点排序修复、三项局部整理、F6活动键盘模式完整移除；技术验证与后续体验分开 |
| [2026-10-23 TUI结构审查](2026-10-23-tui-structure-review.md) | 独立静态审查本轮全部优化；历史锚点排序风险、已修合同漂移及可选局部整理，未运行测试 |
| [2026-10-23 TUI能力证据历史整理](2026-10-23-tui-capability-evidence-history.md) | 从能力文档迁出的阶段执行与验收记录；当前行为和稳定证据仍由能力页拥有 |
| [2026-10-23 TUI优化集中验收](2026-10-23-tui-optimization-acceptance.md) | 用户确认本次间距、视觉边界、消息呈现和光标优化Deferred通过；最终271项TUI回归与本机体验，鼠标复制另立专题 |
| [2026-10-23 第二轮视觉调整](2026-10-23-tui-visual-delivery.md) | 已确认消息间隔、过程缩进、语言弹窗内容布局；253项TUI回归、8组对照及极窄窗口修正，本机安装 |
| [2026-10-23 TUI共享几何收敛](2026-10-23-tui-geometry-delivery.md) | 主布局、输入和对话内容区结构整理；250项TUI回归、11组当前版本画面对比及集中复核，本机安装 |
| [2026-10-23 底部间距收敛](2026-10-23-composer-spacing-delivery.md) | 已确认首轮对照的实现；实际行数提示与帮助留白共用几何，248项TUI回归、11组实现样例及本机安装 |
| [2026-10-23 空态文案清理](2026-10-23-empty-state-copy-cleanup.md) | 两行引导的渲染、三语及生成链路清理；保留后续转型需要核对的独立原型与定位来源 |
| [2026-10-21 TUI间距与视觉边界调研](2026-10-21-tui-spacing-investigation.md) | 从Codex实践目录引入的调研快照；保留Ratatui、间距归属与视觉边界候选，未实施，启动条件归STATUS |
| [2026-10-23 国际化技术交付](2026-10-23-internationalization-delivery.md) | 简繁英、语言优先级与设置、Fluent/typed消息、安装器、824项离线回归及平台验证边界 |
| [2026-10-22 自动标题与TUI性能基准](2026-10-22-titles-and-tui-performance.md) | Codex来源、首个成功回合标题策略、离线回归及500/5,000/10,000回合原始性能数据；后续优化范围归STATUS |
| [2026-10-22 Subagent交付与试用](2026-10-22-subagent-delivery.md) | M1–M4技术证据、安装、试用修复及用户结束测试的范围；原计划见[M1](subagents/M1-plan.md)、[M2](subagents/M2-plan.md)、[M3](subagents/M3-plan.md)、[M4](subagents/M4-plan.md)，偶发协议错误仍由STATUS管理 |
| [2026-10-22 CLI清理与开发安装交付](2026-10-22-development-workflow-delivery.md) | 入口退役、文件恢复保留、构建安装脚本、跨目录启动证据及用户安装启动体验确认；前序状态流水保留为历史上下文 |
| [2026-10-21 架构健康评估](2026-10-21-architecture-health-analysis.md) | 治理前评分、代码统计与建议的固定快照；不代表治理后的健康评分 |
| [2026-10-21 架构治理计划](2026-10-21-architecture-governance-plan.md) | 已执行四阶段的保护边界与原验证设计；本轮机制理解要求已被后续体验-only决定替代 |
| [2026-10-22 持久化中途失败注入](2026-10-22-persistence-fault-injection.md) | write/flush/sync故障矩阵、失败writer停止与销毁不补写、729项默认并行回归及静态检查限制 |
| [2026-10-22 登录测试端口隔离](2026-10-22-login-test-isolation.md) | 临时端口隔离、取消资源归属、723项默认并行回归及当时Clippy限制；持久故障注入由后续独立记录拥有 |
| [2026-10-21 架构治理技术交付](2026-10-21-architecture-governance-delivery.md) | TUI/模型资料/Agent 渐进治理、两次轻量复核及721项串行回归证据；用户验收归 STATUS |
| [2026-10-21 M0.5 原实施计划](2026-10-21-steer-implementation-plan.md) | 从 PRACTICE_PLAN 迁出的 A–E 阶段、代码基线与展示收口两阶段方案；已结束，不作为现行契约 |
| [2026-10-21 M0.5 与 Codex 机制对照](2026-10-21-steer-codex-comparison.md) | 基于 Codex a0498ebc7 的相同主干、拒绝/取消/持久化差异及理解确认；不覆盖旧版本历史 |
| [2026-10-21 M0.5 技术与体验交付](2026-10-21-steer-delivery-and-experience.md) | 用户验收、P1–P13 证据、Codex 对照及复盘；保留最后小修未运行测试的限制，理解复核状态仍由 STATUS 管理 |
| [日志、界面反馈与 Chat 修复交付](2026-10-16-diagnostics-ui-and-chat-closure.md) | 四次已推送提交、阶段验证与真实探针限制；保留原 STATUS 记录，不代表用户验收 |
| [日志 L0–L5 原实施计划](logging-implementation-plan.md) | 已完成路线与原候选选型，当前参数归日志契约 |
| [2026-10-16 模型续接与会话体验收束](2026-10-16-conversation-and-model-closure.md) | 用户验收、近期提交、从STATUS及能力文档迁出的过程记录；新增回归未运行与较早离线结果分别保留 |
| [2026-10-10 模型接入验收与历史证据](2026-10-10-model-access-closure.md) | 从STATUS和操作说明迁出的原阶段记录、真实短样本及验证限制；只用于追溯，未完成候选的启动条件仍归当前STATUS |
| [2026-10-08 DeepSeek专项适配退役](2026-10-08-deepseek-provider-retired.md) | 保留旧专项适配能力记录；当前接入统一归模型服务能力 |
| [2026-09-29 实践 0005 收束](2026-09-29-practice-0005-closure.md) | 整组用户验收关闭结论、M0 输入、并行调度和配置切片证据；过程原文仅供追溯 |
| [2026-09-28 阶段关闭事实快照](2026-09-28-closed-stage-facts.md) | 从 STATUS 迁出的 0003、架构治理和 0004 关闭细节；保留原验证与学习复核事实，不作为活动状态 |
| [2026-09-28 实践 0004 收束](2026-09-28-practice-0004-closure.md) | 原始取消验收与本地重试扩展的来源、C1–C9 证据、无界面回归和 TUI 手动验收分工 |
| [M1–M3 Recap](M1-M3_RECAP.md) | 已结束里程碑的设计取舍与验收来源，保留历史语义 |
| [M0–M4 历史实践计划](M0-M4_PRACTICE_PLAN.md) | 原计划顺序与标准的封存快照，不是当前待办 |
| [2026-09-07 Harness 与文件发现验证快照](2026-09-07-harness-file-discovery.md) | 记录本轮实现、回归和文档治理事实；记录已封存，不代表 M4 验收完成 |
| [2026-09-21 上下文校准与规模验证](2026-09-21-context-calibration.md) | 记录真实 Provider token 校准、摘要质量探针和 500 Turn 历史恢复结果 |
| [2026-09-22 架构健康审核](2026-09-22-architecture-health-review.md) | 记录 0003 收束后的宏观健康判断、低成本整改和带启动条件的剩余主题 |
| [2026-09-07 阶段收束](2026-09-07-stage-closure.md) | 学习者收束决定、后续真实反馈、实际覆盖与文档治理结果 |

归档中的“当前”“后续”只描述记录当时的语境。后来的阶段决定由新的记录保存，不覆盖早期快照；历史标准未全部执行与学习阶段收束可以同时成立。

## 接入方案来源

- [模型接入错误反馈与修复引导](model-access/model-access-diagnostics.md)
- [模型发现与资料补全](model-access/model-catalog-enrichment.md)
- [可配置模型服务：目标架构与工作量评估](model-access/model-service-integration.md)
- [模型服务管理：目标方案](model-access/model-service-management.md)
- [思考开启、档位与能力获取：外部校准](model-access/reasoning-controls-calibration.md)
- [SIWC 正式接入方案：连接、使用与恢复](model-access/siwc-connection-plan.md)
- [SIWC 接入兼容性调查](model-access/siwc-integration.md)
- [SIWC 隔离转换的行为基线](model-access/siwc-port-behavior.md)

## 跨协议续接来源

- [同一会话跨模型续接：代码与架构方案](context-handoff/context-handoff-design.md)
- [跨模型续接渐进实施计划](context-handoff/context-handoff-plan.md)
- [同一会话跨模型续接调研](context-handoff/context-handoff-research.md)

## 对话体验来源

- [CLI 活动过程展示比较：折叠、摘要与详细记录](conversation-experience/2026-10-15-cli-activity-comparison.md)
- [Codex CLI 渲染框架与活动记录闭环调研](conversation-experience/2026-10-15-codex-cli-activity-rendering.md)
- [对话区域渐进式实施计划](conversation-experience/implementation-plan.md)
- [对话区域体验专题](conversation-experience/README.md)
- [对话区域技术实现方案](conversation-experience/technical-design.md)

这些材料保留原设计语境与未采纳选项，已落地规则由当前契约和能力文档维护；延期启动条件归 [DEFERRED](../DEFERRED.md)，是否已启动及下一动作归 STATUS。独立实验的本地源码、临时渲染和外部链接不是本次重新验证的证据。
