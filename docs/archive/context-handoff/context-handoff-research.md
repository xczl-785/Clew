# 同一会话跨模型续接调研

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

调研日期：2026-10-16。本文提供固定版本的源码证据、损失边界和设计建议；不代表已批准实施或已有能力。当前动作归[STATUS](../../STATUS.md)。本次只阅读源码和测试，未运行测试、未调用真实模型。

## 原始问题与重新界定

用户在已有 GPT/SIWC 对话中选择 DeepSeek，希望继续刚才的工作。本工程因为历史携带 Responses 原生状态，在目标 Chat 请求前拒绝。错误原因被合并、回退结果显示不准确是提示缺陷，已单独修复；真正待解决的是同一会话的跨模型续接能力。

成功标准是换模型后仍能利用已有用户要求、助手交流、工具参数与真实结果，并能够切回和重启恢复。不能默认要求新建对话、请原模型再总结一次，或把所有历史压成一段文字。模型不可用时仍应能从本地历史构造下一请求。

用户认为这应是多模型软件的基本能力。源码对照支持将它作为正常使用路径设计，但不能扩张成“所有软件、所有内容、所有模型组合都完全无损”。真正需要分别处理的是：

- 历史事实：谁说过什么、调用了什么、实际返回什么，持久保存。
- 目标请求：把这些事实编码成目标接受的角色、字段和调用关联。
- 原生状态：加密思考、签名、原生压缩窗口等，仅在兼容来源范围内复用。
- 容量：目标窗口不足时的压缩，是另一条件，不应由“切换模型”无条件触发。

此前推荐全文/摘要交接，混淆了本工程当前校验限制与协议本身的限制，并过早接受角色与信息损失。该优先推荐撤回；新建上下文或摘要只适合明确容量/能力边界，不是普通切换的前置要求。

## 软件范围与版本

| 软件 | 固定版本 | 普通切换与保留策略 | 证据边界 |
| --- | --- | --- | --- |
| OpenCode 发布版 | v1.19.1，`4a929747483f9e19b05c7cf944fc0aca6e5111b0` | 保留用户、助手、工具结构；跨模型可读思考转文字，隔离专属 metadata | 发布源码及专项测试源码，未实机运行 |
| OpenCode 开发版 | dev，`e25b7abf8955a4fa1b02b935964cb47db4c3a02a` | 保留结构，可读思考继续交目标适配器；原生 checkpoint 不兼容时可重展开原历史 | 不冒充已发布能力；完整调用链及测试源码 |
| Cline | main，`23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b` | 活动会话更新模型/接入；通用消息转换保留角色、正文、工具参数和结果 | 不宣称任意来源思考签名都兼容 |
| Aider | main，`5dc9490bb35f9729ef2c95d00a19ccd30c26339c` | 切换 coder 时继承历史；编辑格式改变时可能摘要旧消息 | 不是原生工具协议转换的完整对照 |
| Pi | main，`4954d760504c11df9b2cbdc040346107b6a8153d` | 保留正文和工具配对；跨模型删除 thinking 块 | 该选择比 OpenCode 更有损，不能当必然要求 |
| Codex | 本地只读快照，`477cbd9e21e395973b765243f56a8b3a1a2573ac` | 下一 Turn 应用新模型，保留历史并适配；特定条件才压缩 | 同运行体系模型切换，不能代证跨厂商兼容 |

## OpenCode：已发布实现与开发版分别看

### 发布版已经保留结构化历史

[v1.19.1 message-v2.ts](https://github.com/anomalyco/opencode/blob/4a929747483f9e19b05c7cf944fc0aca6e5111b0/packages/opencode/src/session/message-v2.ts#L375)在 provider/model 变化时把非空 reasoning 转为助手文字，并去除模型专属 metadata。用户仍是 user，助手仍是 assistant，工具调用与结果保留关联，而不是把整段对话封成新的用户资料。

[跨模型测试](https://github.com/anomalyco/opencode/blob/4a929747483f9e19b05c7cf944fc0aca6e5111b0/packages/opencode/test/session/message-v2.test.ts#L794)明确检查用户消息、助手正文与 thinking、工具 ID/参数/结果均保留。[transform.ts](https://github.com/anomalyco/opencode/blob/4a929747483f9e19b05c7cf944fc0aca6e5111b0/packages/opencode/src/provider/transform.ts#L303)包含为缺少思考的 DeepSeek assistant 补空 reasoning 及映射 reasoning_content 的处理。这证明兼容适配并非只能退回摘要；不能据此宣称所有服务端均已实测接受。

### 开发版把来源记录和请求表示进一步分开

调用链是：模型选择草稿 → 发送或空 Enter 时 switchModel → 持久化 ModelSelected → 按目标来源选择历史边界 → toLLMMessages → 目标协议序列化。选择模型不会遍历改写旧消息；TUI 点选不等于立即完成会话模型持久化。

关键入口：[prompt](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/tui/src/component/prompt/index.tsx#L1285)、[session](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/src/session/session.ts#L96)、[model-request](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/src/session/model-request.ts#L100)。

[to-llm-message.ts](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/src/session/runner/to-llm-message.ts#L153)保留跨模型的正文与完整可读 reasoning，后者由目标适配器决定表示；错误/中断的可读 reasoning 降为 text。工具 ID、名称、参数和真实结果保留，专属 metadata 在请求中按兼容性剥离。只有 opaque、没有可读内容的 reasoning 无法供异模型使用，但原件不被删除。

### GPT Responses → DeepSeek Chat

[Responses 解析](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/src/protocols/open-responses.ts#L1284)分离可读 summary/content 与 encrypted metadata。[Chat 序列化](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/src/protocols/openai-chat.ts#L436)把可读 reasoning 连接为 reasoning_content；缺少可读内容且 requireReasoning 为真时补空字符串。

[requireReasoning 条件](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/src/protocols/openai-chat.ts#L570)优先使用显式兼容配置，否则依据 reasoningField、DeepSeek provider、端点或模型名识别；不是仅工具轮次或开启 thinking 时才处理。[测试](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/test/provider/openai-compatible-chat.test.ts#L312)覆盖纯文字 assistant 与工具调用 assistant 的空字段。

这里的空字段是目标请求的格式适配，不应写回历史冒充模型实际产生的思考。GPT 的可读摘要也不是 DeepSeek 曾生成的原生思考，来源事实应继续留在原记录。

[DeepSeek 官方说明](https://api-docs.deepseek.com/guides/thinking_mode/)要求带 tools 时回传历史 reasoning_content；它没有完整说明跨供应商历史的摘要或空串处理。不能据此推出外来历史一概非法，也不能仅凭本地序列化测试保证我们的端点接受。具体端点的有限实测仍是后续验收项。

### DeepSeek → Responses 并非必须拥有旧 Responses 原生调用

[lowerToolCall](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/src/protocols/open-responses.ts#L490)用通用调用 ID、name、input 构造 function_call，原生 item id 可选；[工具结果](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/ai/src/protocols/open-responses.ts#L754)构造对应 function_call_output。缺少 Responses 原生状态不是拒绝所有历史工具调用的普遍协议理由。

但反向 reasoning 不对称：该适配器需要目的 provider metadata 才生成原生 reasoning item，DeepSeek 的可读思考会被跳过。正文及工具事实继续保留。因此只能借鉴其分层思路，不能称为任意方向信息全保留。

### 切回、重启与压缩

原始 metadata 仍在持久历史中；切回产生该条消息的模型时可再次复用，后来另一模型的消息则走外来历史转换。这是源码推导，未找到普通 A→B→A 加重启的完整端到端测试，不宣称实测。

[history.ts](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/src/session/history.ts#L78)遇到不兼容的 native checkpoint，会从保留的原始 transcript 重新展开；切回兼容目标可重新使用旧 checkpoint。[测试](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/test/session-provider-context.test.ts#L237)覆盖跨目标展开和持久事件重建。local summary 仍是共同历史边界，不能据此宣称已经压缩的全部原文都会回到模型请求。

[checkpoint 来源](https://github.com/anomalyco/opencode/blob/e25b7abf8955a4fa1b02b935964cb47db4c3a02a/packages/core/src/session/provider-context.ts#L18)比较实际模型、provider、route、protocol 和端点 hash；普通 assistant metadata 复用只比较 providerID/modelID。两者严格程度不同，同名配置改端点仍是借鉴时需单独审视的边界。

## 其他软件对照

### Cline

固定快照的 [updateConnection](https://github.com/cline/cline/blob/23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b/sdk/packages/core/src/runtime/orchestration/session-runtime-orchestrator.ts#L567)更新活动会话模型/接入，clearHistory 是独立操作；[下一 run](https://github.com/cline/cline/blob/23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b/sdk/packages/core/src/runtime/orchestration/session-runtime-orchestrator.ts#L993)从 conversation.getMessages() 获取历史。[模型更新测试](https://github.com/cline/cline/blob/23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b/sdk/packages/core/src/runtime/orchestration/session-runtime-orchestrator.test.ts#L1579)检查下一 run 使用新模型，但没有同时覆盖完整工具历史跨 provider。

[ai-sdk](https://github.com/cline/cline/blob/23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b/sdk/packages/llms/src/providers/ai-sdk.ts#L745)逐条转换 AgentMessage，保留角色、文字、工具 ID/name/input 和 result/output/error；[格式处理](https://github.com/cline/cline/blob/23791b9323aadd91d7dbaea8a8fa262cd2f7ad0b/sdk/packages/shared/src/llms/ai-sdk-format.ts#L808)维持工具配对顺序。

这支持“通用历史 + 目标适配”作为正常路线。其 reasoning/signature 处理不能证明所有跨供应商组合安全；本次不把它作为 GPT→DeepSeek 专项通过证据。

### Aider

[官方使用建议](https://aider.chat/docs/usage/tips.html)明确把 /model 换模型作为继续解决问题的操作，/clear 是独立操作。[cmd_model](https://github.com/Aider-AI/aider/blob/5dc9490bb35f9729ef2c95d00a19ccd30c26339c/aider/commands.py#L87)触发 coder 切换；[Coder.create](https://github.com/Aider-AI/aider/blob/5dc9490bb35f9729ef2c95d00a19ccd30c26339c/aider/coders/base_coder.py#L130)继承已完成和当前消息、文件引用等状态。

例外是编辑格式发生变化且有旧消息、启用 summarize_from_coder 时，会总结已完成消息；同编辑格式切换没有这条强制摘要规则。Aider 能证明续接体验普遍存在，不能替代原生 reasoning/tool 协议兼容证据。

### Pi

[transform-messages](https://github.com/earendil-works/pi/blob/4954d760504c11df9b2cbdc040346107b6a8153d/packages/ai/src/api/transform-messages.ts#L118)按 provider/api/model 判断同源；跨模型删除 thinking、移除签名，保留正文并成对映射工具 ID。[专项测试](https://github.com/earendil-works/pi/blob/4954d760504c11df9b2cbdc040346107b6a8153d/packages/ai/test/transform-messages-cross-model-thinking.test.ts)明确该取舍。其失败消息过滤和缺失结果占位是请求策略，不能将占位写成真实工具执行结果。它展示可行路线，也展示软件之间的信息保留取舍并不一致。

### Codex

本地固定快照的 codex-rs/core/tests/suite/model_switching.rs:378、544 验证下一 Turn 应用设置、按需追加新模型 developer 指令；活动 Turn 的工具续接仍用旧模型。core/src/context_manager/history.rs:235、491 在发送副本上处理调用关联和不支持的媒体，没有每次换模型必摘要的规则。

core/src/session/turn.rs:1032–1277 中，兼容 hash 均存在且变化，或换更小窗口且满足容量条件，才尝试前置压缩。core/tests/suite/compact.rs 有相关条件和 resume 测试源码。turn_context.rs:458 的 with_model 保留原 provider/auth，不能将它解释成通用跨厂商迁移器。参考价值是普通换模型、模型指令更新、容量管理分开处理。

## 信息保留的准确边界

| 信息 | 持久历史 | 目标请求建议 | 不可过度承诺之处 |
| --- | --- | --- | --- |
| 用户要求、助手正文/过程文字 | 保留来源和顺序 | 保留角色、顺序与文字 | 只拿 final_answer 会遗漏 commentary |
| 本地工具调用与真实结果 | 保留 ID、参数、结果及因果 | 编码为目标工具消息，必要时成对映射 ID | 不重执行旧调用，不捏造执行结果 |
| 可读 reasoning/summary | 保留实际内容及来源 | 按目标能力明确映射 | 不保证每个目标都接收原生 reasoning 类型 |
| 加密 reasoning、签名 | 保留原件和兼容身份 | 仅兼容来源复用 | 异模型无法利用，不等于历史永久删除 |
| native checkpoint | 原件与可恢复历史分开 | 不兼容时从可用历史重建 | 本工程远端压缩仍延期 |
| 多媒体、托管工具、超窗口历史 | 保留来源事实 | 各自能力/容量策略 | 普通本地工具结论不能直接外推 |

例如 GPT 已完成“读文件 → 得到输出 → 给出分析”，换 DeepSeek 后仍应看到这组用户/助手/调用/结果，而不是只看到“之前读过文件”的摘要。GPT 的密文留在本地，目标请求使用可移植内容和必要字段适配；切回时再按来源决定复用。这是推荐目标，不是本工程已实现行为。

## 本工程的根因与建议修改方向

当前模型工厂和采样入口以同一套严格原生回放条件检查整段历史。ReasoningOptions::validate_history、Chat 请求转换、Responses 转换/回放多处拒绝异源状态；responses_state 还要求工具 batch 有原生调用状态。这些规则能保护当前直接回放路径，却把“原生状态不能直接复用”扩大成了“整段对话不能继续”。

建议建立明确的数据流：持久历史事实 → 按目标构造请求表示 → 目标协议编码。使用现有 History 类型和清晰的转换职责，不预先引入通用插件注册框架或复制外部整套架构。

1. **补足来源与可移植内容。** Responses raw output 中的过程文字、可读摘要、调用参数不能只靠 final text 获取；Chat reasoning 目前只有 dialect/content，也需审视来源身份。原生 sidecar 与可移植事实分离，避免双份事实各自演化。
2. **拆开三种校验。** 源记录完整性仍严格；原生状态复用按来源检查；目标请求检查发生在投影后。不能简单删除旧门禁，也不能每一层继续以原生不兼容拒绝已转换历史。
3. **双向编码普通工具历史。** Chat 和 Responses 都应从真实 Call/Output 构造目标消息；维护顺序、ID 对应和真实结果。缺失/未收口调用单独处理。
4. **定义 reasoning 适配策略。** 同源完整回传；异源可读内容按目标处理；必要空字段只属于请求。旧数据来源不明不能猜成同源，目标不支持的内容须有明确行为。
5. **让容量估算、实际请求和恢复一致。** 估算应基于目标请求表示；切回和重启重新投影；配置同名但端点/账号变化不得误复用原生状态。普通换模型不依赖原模型再次调用。

首个可验证场景是同一 Thread 内 GPT/SIWC → DeepSeek（含工具）→ GPT/SIWC，覆盖纯文字、可读思考、只有密文、过程文字、多个工具结果和重启。随后覆盖同名配置变更、未完成调用、投影失败、目标失败与更小窗口。测试应断言持久原件不变、角色/工具因果保留、字段适配正确、失败不误报选择成功；真实端点验证需分别记录，不能以序列化通过代替。

## 结论与剩余未知

多模型软件的共同方向是保留一份结构化历史，在发送时适配目标；其能力差异主要落在原生状态、可读思考、媒体和容量边界。OpenCode 为本问题提供最直接证据，其他软件用于校准普遍性和不同取舍。

已足以撤回“普通切换优先全文/摘要交接”的方案。尚需后续设计明确本工程各目标的 reasoning 映射、来源身份与旧记录兼容，并在允许时验证实际 DeepSeek 端点。研究缓存仅在忽略目录 tmp/context-handoff-research/，不作为生产依赖。本次没有修改行为契约或生产代码。
