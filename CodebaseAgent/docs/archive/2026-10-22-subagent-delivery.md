# Subagent 交付与试用记录（2026-10-22）

本记录保存M1–M4实现、修复和验证批次，不是当前执行指令。用户在恢复修复安装后表示“测试完毕”，本轮试用结束；没有逐场景验收表，不据此扩大为所有Provider、平台、异常路径或机制理解均已验收。当前行为见[协作契约](../contracts/SUBAGENT_CONTRACT.md)，能力见[Subagent](../capabilities/subagents.md)，下一动作与未决问题只看[STATUS](../STATUS.md)。

## 交付定位

M1内部创建、M2通信闭环、M3中断关闭及M4恢复已经交付。最后恢复修复为`4b72c2b`，已编译安装；诊断提交`3a6d715`及`be08de9`用于定位独立的偶发Responses错误，不代表其根因已修复。原实施计划见[M1](subagents/M1-plan.md)、[M2](subagents/M2-plan.md)、[M3](subagents/M3-plan.md)、[M4](subagents/M4-plan.md)。

## 当时的交付与规划记录

以下从STATUS迁入，保留验证数量、阶段限制及早期授权语境。诸如“未安装”“待试用”“禁止替换”只描述相应批次，后续安装与用户测试结束以本页开头为准；各批测试不可相加当作同一次全量结果。


M4试用修复：子方创建快照包含界面生效的reasoning，恢复却与基础profile的service_default直接比较，导致未改配置也返回SubagentModelChanged。恢复现先校验service/model/protocol，再以子方保存的reasoning通过AppConfig公共规则重新验证并装配；不读取当前父方或界面偏好，不改写样本及sidecar。新增真实本地HTTP回归在旧逻辑下确认该错误，修复后验证请求保留原档位、旧历史及新Session，并拒绝服务不支持的档位。协作工具19项、AppConfig 13项通过，fmt/diff检查通过；dev-install已编译替换，用户可重启后对原M4子ID直接followup复测。同期保留已验证的未知Responses事件类型/结构诊断增量。

M4技术交付（2026-10-22）：[两增量计划](subagents/M4-plan.md)完成。新增受父Thread与仓库约束的关系目录和生命周期sidecar，list只读发现Unloaded；followup重新准入容量，以原Thread、新Session与原模型身份显式继续。永久close跨会话生效，shutdown只卸载。旧子日志缺少关闭事实，保留可读但拒绝恢复；模型身份变化、损坏历史及占用明确失败。限定跨模块复核未发现阻塞问题。

M4验证：隔离LOCALAPPDATA运行`cargo test --locked -- --test-threads=1`全部通过；独立`cargo test --locked -p responses-protocol -- --test-threads=1`26项通过，覆盖整个workspace。新增catalog 4项、运行时恢复4项、真实工具循环/本地HTTP恢复3项，以及factory身份和崩溃修复验证；未调用外部模型。`cargo fmt --all`、diff空白检查、`cargo build --locked --bin codebase-agent`通过。没有运行dev-install，日常程序SHA256与开始前一致：`41d758ab334662b6ff8ad9340f6ec434c6e2ebde7a763e9743a6a6498d211c2c`。能力文档与试用指南已同步，用户体验与理解复核尚未完成。

后续用户授权安装诊断版本：已执行dev-install成功替换日常程序，一并包含M4。SIWC定向14项测试通过，补充白名单后该诊断测试再次通过；fmt与diff检查通过。当时未复现的GPT协议错误移入STATUS的Deferred，不据此认定subagent运行时故障。用户随后明确授权调试日志随文档提交推送；保留诊断不表示根因已修复。

联合试用发现路径输入被误判为未知命令：已按本地Codex `cb552fb7e` 的`bottom_pane/chat_composer/slash_input.rs::validate_submission`及路径/前导空格测试核对，源码改为首词元命令分类、路径文本放行与前导空格显式文本，并保留本地多行规则。用户随后授权编译替换；隔离LOCALAPPDATA运行`cargo test --bin codebase-agent tui::tests:: -- --test-threads=1`，112通过、2项原有忽略、0失败，包含新增用例与既有命令/别名回归。dev-install已成功构建并替换`C:/Users/Admin/.cargo/bin/codebase-agent.exe`；能力事实与证据已补入[TUI能力文档](../capabilities/tui-conversation.md)。本次为TUI定向验证，未重新运行全库回归，真实终端体验待用户验证。

开发安装与启动专题已获用户体验确认。CLI清理、登录隔离、持久故障注入及架构治理均已技术交付，证据分别见[近期交付](2026-10-22-development-workflow-delivery.md)、[登录验证](2026-10-22-login-test-isolation.md)、[持久化验证](2026-10-22-persistence-fault-injection.md)与[架构治理](2026-10-21-architecture-governance-delivery.md)。该次CLI清理交付的完整Rust回归基线为728通过、10忽略，当前Subagent回归见下文；安装交付另有13项CLI集成与脚本检查，不把不同批次结果相加。

本轮文档治理完成了当前职责与历史归位、过时入口修正、能力证据补齐和本地引用检查；不改变产品功能。安装启动的体验确认不自动扩展为早期结构治理全部交互、真实Provider、长会话压缩或Linux/macOS原生验证；有关问题以后按实际体验反馈定位，本轮不要求机制理解复核。10项既有忽略测试暂不处理；必要验证后直接提交推送的既有授权继续有效。

独立 `interaction-redesign` 任务保持其本地生命周期，当前不代为关闭，也不修改其目录。文档转址兼容边界见[文档入口](../README.md)。

### Subagent 本轮规划输入

M3技术交付（2026-10-22）：两个增量完成。驱动关闭与活动Turn取消分离，中断保持身份并可再次派工；关闭回执共享join，取消等待不丢失收口责任，完成后清理驻留容量。父工具开放interrupt_agent和close_agent，现共七个；子方不获得管理权限。创建9、消息6、生命周期4、运行时内部4共23项定向验证通过；另有4项实际工具循环/本地HTTP生命周期测试。采样前中断吞掉后续触发的回归已证明旧条件失败、新条件通过，跨边界轻量复核无阻塞项。

M3最终完整回归：隔离可写LOCALAPPDATA下`cargo test --workspace --quiet -- --test-threads=1`为796通过、10忽略、0失败；fmt、diff空白检查及文档本地链接通过。首次全量遇到既有CLI严格stderr断言因额外`diagnostic logging: dropped=1`失败，单独cli_views复跑13/13通过，未改代码的完整复跑亦通过；不宣称已修复日志诊断的偶发性。已通过dev-install脚本构建并更新`C:/Users/Admin/.cargo/bin/codebase-agent.exe`。未调用外部模型，真实模型联合试用与用户理解复核仍待进行。

M2技术交付基线（2026-10-22）：常驻子方驱动、有界来源邮箱、忙闲消息与触发接续、终结通知、五个父方工具及日常生命周期接线完成。协调等待不占仓库工作线程；同父Thread换模型保留组，切父Thread、新建、删除当前会话与退出收口。M2结束时未开放M3中断/关闭工具，后续进展见上述M3/M4记录；专用协作UI仍延期。

本阶段轻量复核修正了两个边界：压缩必须保留已记录但未采样的协作原文与来源，并计入完整容量；不可用子方先关闭邮箱准入，再收集未处理触发，避免并发发送遗漏。定向测试固定这两条竞争路径；实际ModelRuntime转换测试覆盖换模型、切换失败、删除其它/当前会话和新建。

M2最终回归：隔离可写LOCALAPPDATA下运行`cargo test --workspace --quiet -- --test-threads=1`，787通过、10忽略、0失败；fmt及diff空白检查通过。生产装配集成使用本地HTTP gate，未调用外部模型；真实模型体验及用户理解复核尚未完成。已通过`scripts/dev-install.ps1`构建并安装debug日常版本到`C:/Users/Admin/.cargo/bin/codebase-agent.exe`。

以下保留M1交付基线；其中尚未接入日常入口的说明仅指M1结束时，已由上述M2交付推进。

M1技术结果：创建独立子方、初始输入提交ACK、启动容量、none/all过滤背景、schema 2持久关系、生产模型装配及内部spawn工具已完成。应用适配具备shutdown并永久关闭准入；实际CLI/TUI注册与切换/退出调用在M2日常开放时接线。内部列表、join和close是生命周期基础，不表示M2/M3模型工具提前交付。入口与证据见[Subagent能力](../capabilities/subagents.md)。

2026-10-22最终验证：隔离可写LOCALAPPDATA下`cargo test --workspace --quiet -- --test-threads=1`共758通过、10忽略、0失败；既有忽略项未改。`cargo fmt --all -- --check`、`git diff --check`及本轮文档本地链接检查通过。初次回归的CLI失败来自默认日志目录不可写，隔离后通过；回归发现并修复创建ACK与worker panic同时就绪时遗留Running状态的问题，gate测试固定该竞争。生产适配测试只访问本地HTTP gate，无外部模型调用；未执行日常安装或宣称用户体验验收。

用户已完成M1场景核对并授权恢复实施。每个M阶段结合software-architecture形成一份渐进计划，内部增量不再写子计划。行为见[协作契约](../contracts/SUBAGENT_CONTRACT.md)，顺序见[M1计划](subagents/M1-plan.md)。M1完成后提供确定性技术证据，M2完成后首次完整功能试用，M3验证中断/关闭，M4验证恢复及整体验收；协作界面仍延期。以下 M0 已确认决定继续沿用：

- Agent 是独立 Thread，父方通过消息、追问与触发执行协作；不引入独立任务实体、任务 ID、任务查询或业务调度系统。
- 普通协作消息在空闲时保留而不启动，触发消息在空闲时开启执行；忙时输入在安全边界进入当前执行，不并发开启第二个 Turn。
- 与收口竞争的触发消息需要后续执行接续；M0.5 极晚记录不保证采样，协调层不能把记录回执直接当成触发义务完成。
- Agent 状态只观察生命周期；业务进展通过对话确认，Running 不表示某条消息已处理。

M1 实施前须明确创建承诺、容量占用和创建失败清理；TUI 的 Queue/取消重提策略不能直接定义父子协作行为。顺序见 [实践组织](../PRACTICE_PLAN.md#实践-0006-的组织)。用户要求以 Codex 已有功能为参照集合，集合外默认不做；每个 M 阶段分别形成渐进式计划，先对齐完整行为，再按可验证结果拆分、连续推进并定期轻量复核。工作节奏采用用户提供的 `C:/Users/Admin/Downloads/工作节奏偏好.md`，不采用此前误给的函数重构指南。Codex 学习仓账本本轮不修改。

