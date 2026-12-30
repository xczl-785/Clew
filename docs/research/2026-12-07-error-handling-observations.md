# CBA 报错处理现状与 OpenCode 对照

记录日期为 2026-12-07。CBA 源码基线为 `14c49bfe18d11f0de6330e2e7493e36fcff5c04f`，OpenCode 代码对照基线为 `fbe30c59c94d37e91828d9c746c8c85667468353`。现场显示对照使用了隔离运行的 OpenCode CLI 2.4.5。本文记录实际行为、证据来源及其限制，供后续讨论时查阅。

## 调查范围与证据

- **现场实测**覆盖 Vertex API Key 请求、Windows 网络路径及 OpenCode CLI 的错误输出。CBA 桌面的初始失败和后续可用由用户观察。
- **源码追踪**覆盖 CBA 的模型适配器、回合终态、桌面和 TUI 展示、接入检查、目录刷新、重试、恢复和本地日志。Responses 额度耗尽等对照场景的具体展示结论来自源码与已有测试断言。
- **OpenCode 对照**覆盖指定版本的供应商错误分类、会话错误转换及重试。安装在另一台机器上的 OpenCode 运行版本、配置和成功请求路径此次没有直接取证。

## Vertex 现场记录

CBA 桌面选择 Vertex API Key 接入下的 `gemini-4-neon`。发送一个简短文本请求后，桌面提示 Google 找不到所选模型或位置，并提供跳转接入设置的入口。该接入保存的是 Google Cloud 项目内绑定服务账号的 Key。CBA 当时发出的原生生成请求使用 `x-goog-api-key`，请求路径不带显式 `projects/{project}/locations/{location}`。 [CBA Google 请求路径](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/gemini.rs#L170-L192) · [Key 请求头](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/gemini.rs#L233-L242)

| 条件 | 观察结果 |
| --- | --- |
| 初次使用当时的本地 HTTP 代理，直接请求无项目路径，同一把 Key，对照 `/v1` 与 `/v1beta1` | 两个版本的 Neon 都返回 HTTP 404，`gemini-3.5-flash` 都返回 HTTP 200 并收到 SSE。 |
| 同一把 Key，在 `/v1` 路径显式带正确项目编号与 `locations/global` | Neon 收到 HTTP 200 和 SSE。后续一次同条件复测超时。该次成功只证明带项目路径可用。 |
| OpenCode CLI 2.4.5 隔离运行，仅提供 `GOOGLE_VERTEX_API_KEY` 并显式设置进程代理，选择 `google-vertex/gemini-4-neon` | CLI 输出 `provider.invalid-request`、HTTP 404、Google 的错误消息和 `response.body`。Google 的消息列出了实际解析到的模型资源路径，其中包含 `locations/asia-southeast1`，并给出资源不可用或项目无访问权的表述。 |
| 用户改用香港出口和 Windows 系统代理 | CBA 在代理客户端的全局模式下恢复，随后用户确认规则模式也可用。调查期间通过当前本地 HTTP 代理复测，无项目的 `/v1` 和 `/v1beta1` 都返回 HTTP 200 和 SSE。不经这个代理的直连对照均超时。 |

`asia-southeast1` 是 Google 在失败响应里给出的资源位置。用户推测早先可能使用日本代理出口，调查没有单独记录失败时的节点，也没有隔离节点、规则模式与 Google 资源位置之间的关系。代理客户端的全局模式与 Vertex 请求路径中的 `locations/global` 分属不同层。

此前提交涉及不同环节。`0f7a942`、`ccb4444` 和 `9c5a54c` 调整目录候选或公共参考。Vertex API Key 的目录候选来自公开参考，发现操作不使用这把 Key 验证模型可用性。`73dc4fb` 调整有效模型能力和思考参数。`14c49bf` 把 Vertex 两条生成路径切到 `/v1beta1`。现场在相同网络条件下对两个版本做过成功与失败对照。 [目录来源](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model_catalog/vertex_catalog.rs#L159-L180) · [API 版本变更](https://github.com/xczl-785/AgentLab/commit/14c49bfe18d11f0de6330e2e7493e36fcff5c04f)

## 正式对话的错误传递

### 供应商适配器

`ModelError` 有类别、可选原因、诊断字符串、临时失败标记及可选事实。事实可携带 HTTP 状态、传输类别、Google 分类或 ADC 等信息。不同适配器实际产生的字段和值有差异。 [错误类型](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/mod.rs#L47-L86) · [失败事实](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/failure_facts.rs#L1-L25)

- **Google HTTP 失败。** 适配器最多读取 16 KiB 正文，从 `google.rpc.ErrorInfo` 提取白名单内的 `reason`。没有匹配时按 HTTP 状态给出默认分类，例如 404 归为 `ModelOrLocation`。返回的 `Gemini` 事实只有状态和分类。Google 正文里的 `error.message`、区域、资源标识和其他元数据在这一层就没有进入错误对象。 [Google 解析和分类](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/gemini.rs#L765-L842)
- **Responses 额度耗尽。** 适配器能从已识别的流内服务错误或结构化 HTTP 429 响应中识别额度耗尽，形成 `RequestRejected` 和 `ProviderQuotaExhausted`，并将其作为永久拒绝处理。桌面终态映射没有这个具体分支，落入通用的 `model_rejected`。 [Responses 额度分类](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/responses.rs#L305-L374) · [桌面终态分类](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/app_server/server.rs#L2026-L2070)
- **传输失败。** 共享 HTTP 错误转换会保留超时、连接、请求等传输类别。请求超时成为 `DeadlineExceeded`，其他传输失败通常成为 `Unavailable`。上述两个大类在正式对话的桌面终态里共同映射到 `model_unavailable`。 [传输错误转换](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/chat_wire.rs#L163-L174) · [桌面终态分类](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/app_server/server.rs#L2026-L2070)

### 回合、桌面、TUI 和日志

| 边界 | 实际保留与展示 |
| --- | --- |
| Agent 回合 | `TurnError::Model` 仍携带类别、原因、诊断字符串和事实。取消、项目指令、上下文限制、压缩、History 和持久化失败各有对应的错误类型。 [TurnError](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/agent/mod.rs#L427-L463) |
| app-server 失败终态 | `turn_result` 把内部错误投影为固定 `failure_kind`。Google 等白名单类别有专门分支，对适用的 Google 失败加上本轮实际尝试的接入 ID，供跳转修复。Google 状态码没有进入本次桌面终态。 [失败终态及接入归属](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/app_server/server.rs#L1980-L2065) |
| 桌面 UI | renderer 按失败码查固定文案。无法识别的码回落到通用提示。本例 `google_model_or_location` 得到“核对模型 ID 与位置”的文字，无法从该码恢复具体区域。 [固定提示](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/desktop/src/renderer/session.ts#L277-L381) · [终态 reducer](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/desktop/src/renderer/session.ts#L979-L1004) |
| TUI | 普通对话错误交给 Rust 的诊断格式化，调用时仍传入具体原因、事实和接入上下文。Google 的 HTTP 状态可与分类文案一起展示，正文丢失的资源位置无法从这里恢复。 [TUI 错误展示入口](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/tui.rs#L4275-L4295) · [Google 状态格式化](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/access_diagnostics.rs#L187-L203) |
| 本地诊断日志 | 模型请求失败记录固定类别和原因。按事实类型另行记录例如 HTTP 状态、Google 分类、ADC 原因或传输种类。通用诊断字符串在 DEBUG 级别也被排除。专门的 Responses DEBUG 诊断能记录有界的协议形状和白名单值。 [模型失败日志](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/mod.rs#L997-L1048) · [Responses 日志约束](../../capabilities/local-diagnostics.md#responses失败诊断) |

对 Vertex 现场而言，**区域从适配器输出开始就已缺失，HTTP 状态则在 app-server 投影给桌面的阶段丢失**。两种信息在不同边界被省略。CBA 的现行模型服务契约明确限制原始响应正文、供应商消息和请求凭据透传。 [模型服务规则](../../capabilities/model-services.md#认证与传输)

## 其他入口与失败生命周期

### 连接检查与目录刷新

`RequestFailure` 允许 Rust 保有本地化提示和稳定的错误码。桌面连接检查把失败转换成 `error.code`，前端根据码生成提示。目录刷新在服务记录上返回 `catalogError` 和 `catalogErrorCode`，界面可按目录操作生成对应反馈。正式桌面会话使用另一条终态分类和文案路径。因此，同一个拒绝从 TUI 对话、桌面对话、连接检查和目录刷新进入时，用户可得到不同粒度的内容。目录接口的 HTTP 失败也有独立含义，例如目录路由 404 与模型生成 404 分开处理。 [应用诊断结构](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/access_diagnostics.rs#L7-L56) · [连接检查投影](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/desktop_data/model_setup.rs#L1039-L1045) · [目录反馈投影](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/desktop_data/model_setup.rs#L879-L887) · [桌面目录反馈](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/desktop/src/renderer/ModelManagement.tsx#L1683-L1694)

### 重试、取消及结果归属

CBA 的适配器给出失败分类和可重试性，Agent 掌握同一 Step 的重试、退避和总期限。运行入口启用重试时，现行契约规定最多三次尝试，前两次失败后的退避分别为 1 秒和 2 秒。重试事件携带失败尝试编号、粗类别和等待时间。达到总期限时可返回期限失败。重试模型请求与重做工具是两件事。既有工具输出仍按原调用登记，取消和失败分别记录终态。 [采样重试](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/agent/mod.rs#L2692-L2761) · [取消及重试契约](../contracts/TURN_CONTROL_CONTRACT.md)

### 历史回看

CBA 的持久失败事件保存 `TurnFailureKind` 的粗分类。恢复层可得到 `RestoredConversationEntry::TurnFailed(kind)`，但桌面恢复投影只生成 `type: "turn_failed"`，不把 `kind` 一并发送。实时终态可用的接入 ID 与原因信息也不在这条历史投影里。本结论针对会话恢复消息，独立运行日志仍有各自的记录。 [写入失败终态](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/agent/mod.rs#L2442-L2455) · [恢复内部分类](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/agent/mod.rs#L1335-L1341) · [桌面恢复投影](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/app_server/server.rs#L2107-L2114)

## 与 OpenCode 的实现对照

| 对照点 | CBA | OpenCode |
| --- | --- | --- |
| 供应商错误分类 | 适配器分别解析供应商错误，形成控制分类及有界事实，例如 Gemini 的白名单原因、Responses 的硬额度判断。 | 公共供应商分类器可综合 HTTP 状态、供应商代码、正文及文本模式，形成有类型的 `AIError`。消息和原始正文可留在错误原因中。 [供应商分类器](https://github.com/anomalyco/opencode/blob/fbe30c59c94d37e91828d9c746c8c85667468353/packages/ai/src/provider-error.ts#L151-L225) |
| 会话错误结构 | 桌面终态突出固定分类，个别类关联本轮实际接入。TUI 可以直接消费 Rust 的状态和原因。 | `SessionError` 同时支持类型、消息、可选状态、可选响应正文与可选等待时间。会话转换器区分无可用路由、供应商拒绝、网络不可达、额度、超时等。Vertex 404 的 CLI 实测同时输出消息和正文。 [会话错误结构](https://github.com/anomalyco/opencode/blob/fbe30c59c94d37e91828d9c746c8c85667468353/packages/schema/src/session-error.ts#L4-L13) · [会话转换](https://github.com/anomalyco/opencode/blob/fbe30c59c94d37e91828d9c746c8c85667468353/packages/core/src/session/to-session-error.ts#L38-L142) |
| 重试 | Agent 在配置的总期限内对同一 Step 做有限重试。适配器的可重试性影响是否进入退避。 | 对一般失败、不可达网络、请求超时和一次性生成采用有差异的限制。限流和服务端暂态失败可使用有上限的供应商等待时间。 [OpenCode 重试策略](https://github.com/anomalyco/opencode/blob/fbe30c59c94d37e91828d9c746c8c85667468353/packages/core/src/model-retry.ts) |
| Vertex Key 与 Windows 代理 | 原生 Key 路由使用无项目的 `/v1beta1`。Gemini HTTP 客户端可读取 Windows 系统代理，并考虑显式代理环境变量。 | 所对照的原生 Key 路由使用无项目的 `/v1`。Windows 桌面与后台服务的文档说明使用进程或服务级代理环境变量，社区记录了系统代理未被后端采用以及 TUN 可用的情况。 [CBA 请求路径](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/model/gemini.rs#L170-L192) · [CBA HTTP 代理实现](https://github.com/xczl-785/Clew/blob/14c49bfe18d11f0de6330e2e7493e36fcff5c04f/CodebaseAgent/src/http_client.rs#L4-L13) · [OpenCode Vertex 路由](https://github.com/anomalyco/opencode/blob/fbe30c59c94d37e91828d9c746c8c85667468353/packages/ai/src/providers/google-vertex.ts#L215-L244) · [OpenCode 网络文档](https://opencode.ai/docs/network/) · [Windows 社区记录](https://github.com/anomalyco/opencode/issues/27892) |

OpenCode 的结构允许正文缺失，项目也有 HTTP 400 正文为空的报告。本次对照能确认 Vertex 样例的消息和正文实际到达 CLI，其他供应商、所有桌面展示路径及 OpenCode 历史恢复的细节没有逐项实测。 [OpenCode 空响应案例](https://github.com/anomalyco/opencode/issues/58746)
