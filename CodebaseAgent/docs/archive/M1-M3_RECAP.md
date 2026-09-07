# M1-M3 Recap

## Lifecycle profile

| 字段 | 值 |
| --- | --- |
| Role | M0-M3 已结束里程碑的紧凑回顾与验收索引 |
| State | `closed / traceback-only` |
| Truth sources | 长期目标看 `MISSION.md`；稳定行为看 `BEHAVIOR_CONTRACT.md`；模块责任看 `ARCHITECTURE.md`；当前实现证据看 `capabilities/` |
| Downstream target | 复盘过去的设计取舍、验收证据或回归来源时使用 |
| Exit condition | M3.3 经交互与 Trace 走查后被学习者接受 |
| Post-exit disposition | 保留为追溯材料；不得据此判断当前阶段或下一动作 |

当前阶段、门禁和唯一推荐动作只看 [STATUS.md](../STATUS.md)。本文件不会随日常推进更新，也不与稳定事实文档竞争权威。

## M0：fixture 与行为剧本

- 确定项目是独立、通用、只读的代码库理解 Agent，而不是 Codex 专用工具。
- 建立 Mission、Behavior Contract、Architecture、Practice Plan、Codex Relationship 与文档路由边界。
- 建立 Rust/C++ 两个确定性 fixture，覆盖入口追踪、跨模块调用、同名干扰和证据不足。
- 固定首个 `search_text -> read_file -> answer` 三步闭环；未读取 `Cargo.toml` 时不得声称已经验证二进制目标声明。

## M1：确定性 Harness

| 切片 | 交付与验收证据 |
| --- | --- |
| M1.1 无工具最小循环 | 建立 Rust package、Model 契约、测试专用确定性替身和结构化模型失败；测试证明最终文本原样返回、模型失败保留分类与诊断。学习者确认 Agent 是控制主体，Interface 拥有本地化提示。 |
| M1.2 单次工具闭环 | 实现 ScriptedTool、InMemoryHistory、FunctionCall/Output 和最小 Trace；正常闭环、工具失败继续、模型失败和 History 拒绝均有确定性证据。学习者走查 Call/Output 因果和 Trace。 |
| M1.3 完整 R1 | 实现 RepositoryBinding、RepositoryPath、ToolRegistry 及 `list_files`、`search_text`、`read_file`；fixture 上跑通搜索—读取—回答。路径、文件、匹配和模型可见输出均有硬上限。 |
| M1.4 可靠性门禁 | 引入 Thread/Session/Turn/Step/EventSequence 强类型身份、模型请求预算和带作用域 TraceRecord；正常、对抗和失败路径通过回归。外部 Trace 投递明确不属于 Harness 语义。 |

M1 最终固定的关键边界：

- Agent 生成内部 CallId；ProviderCallId 由 Model adapter 捕获；History 保存两者映射并校验 Call/Output。
- History 拒绝 Call 时不执行工具，拒绝 Output 时不继续请求 Model。
- Repository Binding 是路径安全唯一事实源：只接受根内相对路径，解析符号链接后复验边界与敏感路径；M1 不承诺抵御对抗性 TOCTOU 替换。
- `ask` 与 `trace` 是同一执行契约的不同视图；前者不混入 Trace，后者不回显问题、工具正文、最终回答或模型诊断。
- 模型请求预算只计算 `Model::sample` 次数，是确定终止的最后保险；它不冒充工具、Token、费用、墙钟或主动循环检测预算。
- M1 的聚焦门禁曾分别以 26 个测试和 29 个测试完成工具/R1、模型请求预算与生命周期阶段验收；后续回归继续由当前测试集拥有。

## M2：真实模型与上下文组装

### Provider 决定

- ChatGPT/Codex 账号登录不作为独立应用的 OpenAI API 凭据；首个真实 Provider 选择 DeepSeek。
- 使用 `genai` 承担传输与供应商协议；凭据只从进程环境或被 Git 忽略的 `.env.local` 读取，应用不写入、不回显 key。
- 首版显式关闭 DeepSeek thinking，避免在通用 History 尚不保存 `reasoning_content` 时产生不完整协议状态。
- 首版不自动重试；一次 Agent 模型请求只触发一次 Provider 请求。
- Provider 连接、读取空闲和 Agent 总期限分别建模；30 秒等待阈值只产生观察事件，不声称 Provider 已失活。
- `genai` 会过滤 Provider SSE keepalive，但底层 HTTP read timeout 仍由原始网络读取重置；当时的可靠性设计不依赖把 keepalive 暴露给 Agent。

### 实现与验证

- Model、Agent、CLI 和测试迁移为异步边界；三个工具拥有供应商无关 ToolSpec。
- DeepSeek adapter 映射 instructions、History、ToolSpec、ProviderCallId、流式最终文本和有序工具调用批次，并稳定拒绝畸形参数与空响应。
- 一个 Provider 响应可产生有序 FunctionCallBatch；History 原子记录完整批次后才串行执行，普通工具失败不取消同批后续调用。
- `AgentLimits` 显式拥有模型请求数、工具调用总数与并行上限；当前只接受并行上限 1，避免配置声明超出实现能力。
- Agent 在每个 Step 将稳定 instructions、完整运行态 History 和当前 ToolSpec 组装为 ModelRequest；instructions 不进入 History，Provider adapter 只负责协议映射。
- Rust fixture 的真实 DeepSeek Trace 完成四个 Step、四个工具调用和最终回答；同一响应中的两个调用验证批次原子写入、Provider 顺序执行和全部 Output 完成后再采样。
- C++ C1 验证声明、定义与调用证据；C2 在实际搜索、读取后明确仓库缺少实现。C2 使用 6 个 Step、13 个工具调用，成为上下文增长和工具预算的首个真实样本。
- M2 后只读评测发现并修复两个 P1 契约漏洞：符号链接规范化后重新检查敏感目标；三个仓库工具的最终 JSON 序列化结果统一满足 32 KiB 后置条件。
- ScriptedModel 从产品库、公开导出和 CLI composition root 移除；等价确定性替身只保留在 `tests/support/`。

学习复核最终确认：History 是 Session 中已经发生、可投影给模型的事实；ModelRequest 是某个 Step 的完整请求投影；instructions 与 ToolSpec 是当前控制和能力输入，不是持久 History，也不等同于 Codex rollout。

## M3：持久事实、恢复与容量

### 设计基线

- 持久 Thread 事实、Session 运行态 History、每 Step ModelRequest 分层拥有；恢复创建新 Session，不复活旧对象、文件句柄、网络请求或异步任务。
- `TurnCompleted` 和 `TurnFailed` 是终态；无终态旧 Turn 才追加 `Interrupted`。
- 悬空 Call 不自动重试；恢复追加 `CallOutcomeUnknown`，并投影为明确不可作为仓库证据的错误 Output。
- Thread 使用独立全局记录顺序；持久 Call 引用包含 Session 作用域，不能假定 CallId 或 ProviderCallId 跨 Session 唯一。
- 写入顺序遵循“先持久化事实，再推进副作用”：UserMessage 在 Model 前，FunctionCallBatch 在工具前，Output 在下一次 Model 前，AssistantMessage 与 TurnCompleted 在宣告成功前。

### 切片与门禁

| 切片 | 交付与验收证据 |
| --- | --- |
| M3.1 正常恢复 | JSONL 记录 Thread 范围顺序与来源作用域；完整成功/失败 Turn 在新 Session 中重建 History，并重新验证 Repository Binding。提供 `thread create/show` 和 `ask|trace --resume`。10 条聚焦恢复测试及 CLI 生命周期回归通过。 |
| M3.2 崩溃恢复 | 无终态 Turn 幂等追加 Interrupted；悬空 Call 先追加 OutcomeUnknown；真实 Output 保留、未提交 Assistant 不投影；残缺末行可修剪，中部坏记录稳定失败；OS sidecar 锁阻止第二 writer。8 条故障测试和 walkthrough 覆盖实际修复报告、新 Session History 与重复恢复。 |
| M3.3 容量与 checkpoint | 完整 ModelRequest 以供应商无关规范 JSON UTF-8 字节计量；超限在 Provider 前记录 Trace、持久化 `TurnFailed(context_limit)` 并稳定失败。显式 `thread compact --summary-file` 追加 checkpoint；旧日志完整保留，恢复使用最近摘要加后续事实。空摘要、伪造边界、Provider 映射、CLI 和 walkthrough 均通过。 |

M3.3 经学习者实际交互与 Trace 走查后被接受；至此 M1-M3 主线关闭，项目进入 M4 真实仓库压力测试。

## 跨阶段保留的设计取舍

- 工程与 `D:\Program\codex`、其 workspace 和版本控制保持独立；Codex 只作为学习资料、行为对照和后期压力测试仓库。
- 默认实现语言为 Rust，Repository Binding、工具契约和目标仓库保持语言无关。
- 关键控制面由学习者理解并确认；Provider/SDK 映射、惯用 Rust 和测试脚手架等机械实现可由 Agent 主导。
- 状态所有权、History 可见性、恢复、终止、重试、Call/Output 因果和安全边界属于控制面；每个切片都需经过场景整理、对抗审查、实现、验证和学习复核。
- 取消、真正的并行工具和 Subagent 未进入 M1-M4 主线；它们仍按 `PRACTICE_PLAN.md` 的进入条件处理。
