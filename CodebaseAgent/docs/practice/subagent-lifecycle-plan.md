# OPT-06：运行席位、冷恢复与续派的同一条链

基线 `d5b4ac5`。原反馈 NEW 616/617 是创建被容量拒绝；627/630、639/644 是续派送达而非模型已读，650/653 是子方沿旧任务只读文字自拒，没有看到宿主拒写记录。保留三种事实的区别。

## 目标与所有权

- **执行准入与驻留分开。** `SubagentRuntime` 已是单个根会话对直接子方的 owner；保留有意的 max_agents 值和 0 禁用，变为实际执行/已准入的候补首轮/续派上限。运行中追加给同一 child 不多占；空闲派工在写入 Inbox 前准入；真满立即拒绝，不补排另一任务。完成、已停止且真实终态释放席位，其他 resource owner 保留其占用事实。
- **驻留压力只卸可安全冷开者。** 复用现有 Child 状态、真实 owner 和 worker join；不新增回收线程。持久完成而且无未消费消息、无未结合并/审批、无待持久化或受监管/有归属资源时才可选。不把任务结束当命令、遗留 worker 或冷 writer 已释放。运行满和驻留确受资源钉住分别回执。仅卸载并正常 join 不写永久关闭；按原恢复逻辑保 ID/项目/模型及历史，冷开新 Session，绝不重放旧执行。关闭继续持久关停，Stop 只取消当前执行，不等同关闭。
- **新派工与旧工作分开。** 沿既有结构化 Trigger、消息 ID、真实父来源定义当前 assignment，之前 task-only 指示保留历史但不持续约束此次派工。普通 send 不触发；运行中的 Trigger 由原单 owner 在安全边界处理，不另开并发 Turn。同一真实权限来源与准入路径不变；自然语言不能扩大权限。用既有 accepted / recorded / 开始采样 / 终态来源让调用方核对，未入模型明确不能称完成。身份、邮箱、本来已有的新轮准备、配置与父策略保持独立，不建新调度器/任务表。
- **参照源码**：Codex 固定 `2d42293d1d32079068f1e4ed8aa70fdbf146ec01` 的活跃/驻留、owner 收尾和 Thread 恢复；OpenCode 固定 `891bb1ba27226896e237752663fa4d9e5067ed1d` 的同 ID 单执行与 steering。以实际代码与测试做校准，进一步附片段和许可证。暂不引入新的第三方依赖、逐代码归属以实际采纳为准。

## 阶段与门槛

1. 将真在跑满、完成后可创建、同 ID 冷回排入同一真实子 model/host 夹具。加资源钉住、待消息、结束/关闭/Stop 争用的定向反例。持久 JSONL 独占 writer，不得在 join 之前二次装配，不得漏已受理的派工。只改子 owner，不动普通工具调度；可给各现有 resource owner 增加精确只读查询。
2. 真请求验证同一 child 首派只调研、后派明确实施：后次可识别新 assignment 而保历史，已授权确实写、真 deny 不写；收、录、实际请求、终态同一个已有 ID。运行中只一条 loop；停止、迟到、失败和普通消息保原语义。结果可核、不以模型自述作实证。
3. 复验现有离线列表/关闭/恢复、父子权限、TUI/GUI 只读显示边界及受控回环请求。只做必要定向检查；Windows、真实供应商不冒称实测。门槛关闭才正常合主，独立读回后仅清本专项。

不含普通工具调度、OPT-05、Neon、Goal、fork、跨工作区、角色/权限管理或大 UI 改造。已受保护的现有语义直接保留或加强对应测试。

### 固定源码和适配

- Codex Apache-2.0：[LICENSE](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/LICENSE)、[NOTICE](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/NOTICE)。直接参考 [execution.rs](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/agent/control/execution.rs#L17-L85) 的执行准入与释放、[residency.rs](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/agent/control/residency.rs#L37-L118) 的封口/等原实例回收后再移表，以及 [resume.rs](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/agent/control/resume.rs#L21-L98) 的原身份/关系校验。映射到 CBA 现有 Runtime registry、Mailbox 原子空闲封口、受监督工具和 CommandSessions 自己的资源事实。没有照抄计数器或框架。Codex 的 [interrupted eviction 测试](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/agent/control/residency_tests.rs#L162-L238) 允许该版本部分中断身份回收后不能重载；CBA 有已有 durable identity，保留同 ID 与原权限，永久关闭则既有持久拒绝。
- OpenCode MIT：[LICENSE](https://github.com/anomalyco/opencode/blob/891bb1ba27226896e237752663fa4d9e5067ed1d/LICENSE)。参考 [subagent.ts](https://github.com/anomalyco/opencode/blob/891bb1ba27226896e237752663fa4d9e5067ed1d/packages/core/src/tool/plugin/subagent.ts#L111-L188)、[run-coordinator.ts](https://github.com/anomalyco/opencode/blob/891bb1ba27226896e237752663fa4d9e5067ed1d/packages/core/src/session/run-coordinator.ts#L122-L175) 的同 ID single-flight、忙与闲两条落点，以及 [真实受控并发测试](https://github.com/anomalyco/opencode/blob/891bb1ba27226896e237752663fa4d9e5067ed1d/packages/core/test/tool-subagent.test.ts#L595-L650)。适配现有 Child driver 和 Trigger；不引入它的角色切换、重启 outbox、作业框架。两家仅参照具体开源代码和测试机制，无直接源码移植。

## 验收与恢复边界

- 基线真红：执行中的 A 挡住 B 合理；A 的真实模型请求结束且 durable Turn 已完成后，B 仍误报 SubagentCapacityReached。同一生产装配回环，修后 B 可开，A 按原 ID 在新 Session 只执行新任务。父邮箱满时结果投递失败，即使 A 卸载，同一父组列表仍返回 false；不增加可靠补投，不承诺跨进程可追溯投递。
- 同一 child 先调查、后明确实施。真实 Mac Seatbelt 允许合成工作文件仅写一次，拒绝 .git 下受保护文件且原内容不变。JSONL、实际子模型请求、父模型读到的终态都核同一 Trigger ID。Busy 下两次接纳合在一条持续 Turn，模型启动不并行、各输入落盘一次；普通 send 不开轮。旧持久原话未回写；升级后已有 Trigger 最早投影文字会改变一次，不强制改写持久记录。
- 05 交界：子轮结束后原命令继续，真实退出前不卸；真实退出后未消费的命令完成/输出仍不卸。只在真实后续派工读到完成并消费同一命令输出后可安全卸载，随后 A 原 ID 冷续。无需为了释放席位而杀命令；不改 05 普通会话调度。
- 受控前置失败：A 的下一次任务在真正 TurnStarted 前读取规则失败，回执不标已记录或已采样，其以前的可恢复终态不受影响。B 仍可准入，A 的旧 writer 已收口、文件可重新取得，不修改旧事实。
- 定向：宿主 8、应用生命周期（真实 loopback，其中含 Mac 沙箱和后台命令）8、库级恢复 4、应用恢复 6、只读子会话视图 8、请求准备与实际采样分离 1、TUI 屏幕状态/交互 18（另有原有手工 export 测试忽略）；Rust all-targets、格式/补丁检查、Desktop TypeScript 检查。没有运行真实外部供应商、Windows 或原生桌面 UI，不宣称这些通过。
