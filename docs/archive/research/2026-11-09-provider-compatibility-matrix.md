# 厂商协议兼容矩阵与 SDK 责任边界

核查日期：2026-11-09。本文是实施前资料评估，回答「复用客户端后还需要哪些厂商适配」，不代表接入已经实现或通过真实端点验收。执行顺序仍归[渐进计划](../plans/model-provider-expansion-plan.md)，CBA 当前实现判断复用[扩展建议](2026-11-09-provider-expansion-proposal.md)及[模型服务规则](../../../capabilities/model-services.md#行为规则)。本轮没有读取凭据、请求模型或修改生产代码。

结论中的「支持」指当前官方文档明确列出；「建议」是面向 CBA 的选择；「未验证」是资料未建立或本轮未执行的行为。公开文档中的样例不是账号实测，目录也不是协议和权限的完整保证。

## 影响实施选择的结论

可以复用 Chat/Responses 客户端，但不能依赖同一个 OpenAI 请求结构原样通吃全部服务。必须分别处理角色语义、思考回传、可选参数、会话身份及产品端点。通常这是围绕已有协议的薄适配，不是为每家再写完整 Agent。

DeepSeek 和 MiMo 已有明确 Responses 依据；Go 新 gateway 可以通过 Responses 访问其文本模型。Chat 仍有直接覆盖价值，GLM 和 MiniMax 本轮可核实的基线是 Chat。百炼建议在已列模型上优先完成 Responses，验收时把其输入限额纳入预算；自动截断是需处理的边界，不是据此否定 Responses。Kimi 也支持 Responses，但只应给明确列出的模型采用该默认。

## 服务身份、协议和目录

以下默认均为通过适配验收后的新配置建议，旧 profile 不自动迁移。地址中的产品、地区和 workspace 属于服务身份，不能在失败后自动改成另一个地址。

| 服务范围 | 文档化协议与建议 | 生成入口、认证及目录 |
| --- | --- | --- |
| OpenAI API | Chat 与 Responses 均保留；新接入建议 Responses，按模型能力约束 | `https://api.openai.com/v1/responses`；Bearer API key；`GET /v1/models`。API 接入与 CBA 既有 SIWC 身份分别处理，不因 SDK 相同合并认证。[迁移指南](https://developers.openai.com/api/docs/guides/migrate-to-responses)、[模型目录](https://developers.openai.com/api/reference/resources/models/methods/list) |
| DeepSeek API | Chat、Responses、Messages；CBA 建议先对 `deepseek-flash` / `deepseek-v4-pro` 完成 Responses | 官方 Responses 示例 base 为 `https://api.deepseek.com`，即 `/responses`；Bearer key；`GET /models` 提供窗口、输出上限、模态、effort 等元数据。当前 `api_capabilities` 展示 Messages 的 system 更新方式，不是一个可直接读取的 Responses 支持布尔值。[Responses](https://api-docs.deepseek.com/guides/responses_api/)、[目录 schema](https://api-docs.deepseek.com/api/list-models/) |
| MiMo API | Chat、Responses；明确列出的 v2.6 文本模型建议 Responses | `https://api.xiaomimimo.com/v1/responses`；`api-key` 或 Bearer；目录 `GET /v1/models` 仅列 id 等基础字段，不能从目录推出思考/协议能力。[Responses](https://mimo.mi.com/docs/en-US/api/chat/responses)、[目录](https://mimo.mi.com/docs/zh-CN/api/model/list-models-get) |
| MiMo Token Plan | 官方 Codex 配置明确使用 Responses；不能以 API 端实测代替套餐端证据 | 中国区示例 `https://token-plan-cn.xiaomimimo.com/v1`，个人 `tp-`、团队 `ttp-` 凭据；API 示例为 `sk-`，来源和 base 不同。套餐目录的实际可见模型/元数据仍待独立核对，不把 API 目录原样复制成套餐承诺。[官方配置](https://mimo.mi.com/docs/en-US/tokenplan/integration/codex-configuration) |
| OpenCode Go 新 Console gateway | Responses、Chat、Messages、Gemini；官方说明每种 API 都可服务全部 paid/Go 文本模型，原生不匹配时翻译。CBA 第一批建议只用 Responses | 根 `https://opencode.ai/inference/go`；生成追加 `/openai/v1/responses`；目录独立为 `https://opencode.ai/inference/go/v1/models`。Console key 必须属于有 Go 订阅的 workspace；按量服务根为 `/inference`，不混用旧 `/zen/go`。[Harnesses](https://opencode.ai/docs/console/harnesses/)、[Go](https://opencode.ai/docs/console/go/) |
| 百炼 / Qwen | Chat、Responses 及其他兼容/原生格式；先选择一个产品/地区。Responses 默认需要先解决下述截断问题 | 新按量 Responses 地址形如 `https://{WorkspaceId}.cn-beijing.maas.aliyuncs.com/compatible-mode/v1/responses`；Bearer key 需匹配地区/workspace。旧 `/api/v2/apps/protocols/compatible-mode/v1/responses` 停止维护。目录路径与 Token/Coding Plan 身份要在选定产品切片核实，本轮不推定所有产品都有同一目录。[总览](https://help.aliyun.com/zh/model-studio/qwen-api-reference/)、[Responses](https://help.aliyun.com/zh/model-studio/qwen-api-via-openai-responses)、[错误与身份边界](https://help.aliyun.com/en/model-studio/error-code-start) |
| Z.AI / GLM 国际 API | 已核实 Chat；建议第一批沿用 Chat。未在本轮官方 API 索引建立 Responses 支持依据 | 标准 API `https://api.z.ai/api/paas/v4/chat/completions`，Bearer Standard API key；Coding Plan 使用专用 endpoint。国内智谱服务、套餐与标准 API 不视为同一接入。未找到可作为自动模型目录契约的官方列表接口，不猜 `/models`。[Quick Start](https://docs.z.ai/guides/overview/quick-start)、[官方索引](https://docs.z.ai/llms.txt) |
| Kimi 国际 API | Chat、Responses、Messages；Responses 当前明确列 `kimi-k3.1-pro`、`kimi-k3.1-pro-highspeed`、`kimi-k3`，可对这些模型优先评估 Responses | `https://api.moonshot.ai/v1/responses`，Bearer API key；`GET /v1/models`。国内端点及 Kimi Code 套餐需独立核对；不要从品牌或模型名推定同身份。[Quickstart](https://platform.kimi.ai/docs/get-your-api-key)、[Responses](https://platform.kimi.ai/docs/api/responses)、[目录](https://platform.kimi.ai/docs/api/list-models) |
| MiniMax 国际 API | 已核实 OpenAI Chat 兼容；第一批建议 Chat，不把「OpenAI compatible」解释成 Responses | `https://api.minimax.io/v1/chat/completions`，Bearer key；当前该页模型为 M3.1 Flash / M3。按量 API key 与 M Plan Subscription Key 分开，不能互换；本轮未建立动态目录接口契约，不凭惯例拼 `/models`。[Chat 参考](https://platform.minimax.io/docs/api-reference/text-openai-api)、[API key/Subscription Key 区别](https://platform.minimax.io/protocol/paid-agreement) |

## 会改变请求与历史的差异

### DeepSeek：同名字段不代表同义

官方 Responses 兼容表明确：`developer` 当作 `user`；`instructions` 插入首条 system；`reasoning.content` 明文合并进相邻 assistant，`summary` 和 `encrypted_content` 不支持。必须先确定 CBA 的开发者/系统指令投影，不能因 SDK 能序列化 developer 就假定指令优先级成立。

API 无状态，需客户端带完整历史；`include`、`prompt_cache_key`、`previous_response_id` 等不支持，未支持顶层参数通常静默忽略。`parallel_tool_calls` 忽略且始终开启。SSE 以 completed / incomplete / failed 收束，没有 `[DONE]`；文本思考走 `response.reasoning_text.*`。[官方兼容表与流事件](https://api-docs.deepseek.com/guides/responses_api/)

因此 SDK 选型必须能保留明文 reasoning item 和这些事件；不能只保留 OpenAI summary/密文，或以 HTTP 200、流结束作为完整回复。目录、终态 usage、工具 call_id 往返仍需夹具和真实端点分层验证。

### MiMo：开关语义、明文思考和独立套餐

官方 Responses 页面正文及其嵌入 schema 已通过直接 HTTP 读取核对（浏览工具本次未能抽取该页正文）：入/出 Reasoning 项使用 `content:[{type:"reasoning_text",text:...}]`，输出 schema 未列 summary；这是字段文档证据，**不是实际响应必然省略 summary 的实测结论**。手动管理上下文时要求把 reasoning 项带入后续 input。页面列 reasoning_text delta/done 与 completed/incomplete 事件。不能据此保证完整失败流与 CBA 终态校验完全一致，仍需样本。CBA 当前强制 summary 的准入必须先对这种已文档化 content 形态作精确验证，不能用伪造空 summary 代替原事实。

`reasoning.effort=none` 关闭，其余有效值当前都是开启，不能在 UI 表达成真实多档强度；思考开启时 temperature/top_p 使用模型固定默认。`tool_choice` 只保证 auto，其他值服务端去除后仍按 auto；background、previous_response_id、context_management 等可能忽略或报错。[Responses 参考](https://mimo.mi.com/docs/en-US/api/chat/responses)

该页另一个 agent_message 的 encrypted content 类型明确注明 MiMo 内容实际为明文、没有解密；这不是 Reasoning 输出具备 OpenAI 加密续接的承诺。Codex 配置里的 `model_supports_reasoning_summaries=true` 同样不能覆盖具体 wire schema；示例自身设置 summary=none。[Codex 配置](https://mimo.mi.com/docs/en-US/tokenplan/integration/codex-configuration)

API 和 Token Plan 复用协议适配是合理推断，两个端点身份、目录和实际流验证仍需分别记录。官方 Codex 的 freeform lite 模型目录配置属于 Codex 自定义工具需求，不直接成为 CBA function tools 的必要依赖。

### Go：Responses 足以覆盖协议入口，不能据此声称无损

当前官方明确允许各 API 覆盖 Go 文本模型，因此为了接 Go 立即新增 Messages/Gemini 协议没有必要。网关可能翻译，思考状态、签名、缓存、模型工具限制和 usage 扩展的跨格式保真没有由这一句话全部保证；不能把底层 Claude/Gemini 原生能力自动标成 CBA 已支持。[Harnesses](https://opencode.ai/docs/console/harnesses/)

每个 conversation 必须持续发送稳定 `x-opencode-session`，客户端应使用自己可识别的 User-Agent，而非默认 SDK/HTTP 库 UA。辅助请求也属于此范围；Go 文档列出的客户端问题恰好包括「部分 adapter 遗漏会话」。模型是否可用还受 workspace 订阅、区域/隐私设置影响；外部 Harness 对 free-tier chat 模型会收到 403。[Go 客户端要求](https://opencode.ai/docs/console/go/)

这些要求由 CBA 会话/运行时冻结和 Go 请求适配共同负责。SDK 允许设置默认 Header 有帮助，但不能自动决定主方、子方、reviewer、压缩请求的对话身份。

### 百炼：先明确截断，再选默认

Responses 仅处理文档列出的参数，其他 OpenAI 参数忽略；官方将输入约为模型窗口的 80%、超过后自动截断而非报错列为接口限制，没有将它描述成可选开关。本次完整页面中没有找到 `truncation` 请求参数或关闭截断的已文档化方式，因此不能宣称可发送 OpenAI 的 `truncation=disabled` 来解决。当前 CBA 对历史完整性和压缩拥有自己的边界，需要按该 API 的有效输入限额做预算并留余量；具体截断粒度、精确阈值和临界表现仍待核实。建议在明确模型/产品上完成这些验证后用 Responses 作为新建默认，保留旧 Chat profile。[官方限制](https://help.aliyun.com/zh/model-studio/qwen-api-via-openai-responses)

同页提供 reasoning.effort、session cache Header 等厂商能力；这些不是 OpenAI SDK 自带的跨厂商保证。地区 key 与 endpoint 不匹配、Token Plan 和 Coding Plan 地址混用都有官方明确错误说明。[身份错误](https://help.aliyun.com/en/model-studio/error-code-start)

### GLM、Kimi、MiniMax：保留思考的方式也不同

| 接入 | 官方证据 | CBA/SDK 必须保留的行为 |
| --- | --- | --- |
| GLM Chat | `thinking`、`clear_thinking` 是额外请求体；Preserved Thinking 在 Coding Plan 默认开启，在标准 API 默认关闭；开启需完整、原序回传 reasoning_content。部分当前模型强制思考，不能关。[Thinking Mode](https://docs.z.ai/guides/capabilities/thinking-mode) | 客户端类型不能丢扩展字段；能力按模型和产品确定，不把统一「关闭」按钮发给不支持模型。工具分片按 index 合并，保留 id 并用 tool_call_id 回传。工具流文档内部出现旧 glm-5 限制文字与新 glm-5.3 样例并存，具体模型范围仍需核实。[工具流](https://docs.z.ai/guides/capabilities/stream-tool) |
| Kimi Responses | 官方 schema：developer 作为 system instruction；输入 reasoning.content 优先于 summary，输出为 summary_text，encrypted_content **始终 null**。effort 列 low/high/max，tool_choice 只有 auto；store=false，previous_response_id/conversation=null。流列 summary 事件和 completed/incomplete/failed。[参考及其官方 Markdown schema](https://platform.kimi.ai/docs/api/responses.md) | 不依据页面自动生成示例里的 `<string>` 密文、store=true 判断能力，应以字段说明为准。完整 output 原样续接，function_call_output.call_id 对应 function_call.call_id，不能用 item.id 代替；缓存还有独立的 prompt_cache_options 与 cache_write_tokens。[工具/缓存说明](https://platform.kimi.ai/docs/api/responses) |
| MiniMax Chat | M3.1 Flash 必须思考，disabled/none 会 400；思考内容在 reasoning_content；多轮工具需完整回传 assistant 回复、tool_calls、reasoning_content。temperature 无效，推荐 max_completion_tokens，输出限额包含思考。[官方 Chat 参考](https://platform.minimax.io/docs/api-reference/text-openai-api) | 不是统一思考开关、统一 effort 枚举能覆盖。解析器需保留额外 reasoning 字段，不能仅提取 content；流 token usage 需要 include_usage。完整工具终态和重启恢复仍待样本，不由官方短示例代替 |

## 后续原生协议边界

Anthropic 原生 Messages 和 Gemini 原生协议是新的 wire/history 适配，不只是一个新的 base URL。引入其官方 SDK也不会替代 CBA 的 Turn、工具权限、取消、Call/Output 因果及存储责任。

- Anthropic 的 OpenAI Chat 兼容层不返回 Claude thinking，不提供 prompt caching，function strict 被忽略，并把 system/developer 提到最前拼接；因此不能靠该兼容层承诺原生能力。[兼容限制](https://platform.claude.com/docs/en/cli-sdks-libraries/libraries/openai-sdk)。后续 Messages 需独立处理内容块、tool_use/tool_result、thinking/signature、stop reason/流终态、缓存及身份/version/workspace Header。当前官方参考已出现 API version 2026-10-21，且 version Header 列 optional，不能照搬旧「永远必须 2023-06-01」假设。[当前 Messages 参考](https://platform.claude.com/docs/en/api/messages/create)
- Gemini 官方提供 Chat 兼容，且已明确 Gemini 3 Chat 兼容层支持 thought signatures；不能声称兼容层必然没有签名。[兼容说明](https://ai.google.dev/gemini-api/docs/openai)。但原生 content/parts、模型级 thinking 配置、签名原样回传、functionCall/functionResponse 和 finish/usage 仍需专门映射；官方 SDK可自动处理其支持路径的签名，不等于任意统一历史结构都无损。[工具调用](https://ai.google.dev/gemini-api/docs/function-calling)、[签名](https://ai.google.dev/gemini-api/docs/thought-signatures)。本轮未建立 Google Responses 接口支持依据，结论仅限官方已文档化兼容路径。

## 可复用什么，还必须保留什么

| 责任 | 适合 SDK/通用客户端复用 | 仍属于 CBA 或薄厂商适配 |
| --- | --- | --- |
| HTTP、JSON、SSE、取消 | 请求类型、编码、流读取、错误载体；需评估是否支持当前代理/超时和关闭自动重试 | 控制重试与工具副作用，不通过失败自动换协议/套餐 |
| 厂商参数 | 标准字段和可保留的扩展字段 | 已核实模型的白名单/默认，unsupported 字段剔除；角色投影、effort/开关真实语义 |
| 会话和认证 | Header 注入和 Bearer/API key 编码 | 产品/地区/套餐身份、稳定 Go session、冻结配置与密钥保护 |
| 流输出 | 反序列化 event、文本/参数分片 | 工具 id 因果、终态准入、计量、完整 reasoning 原事实、恢复后的续接范围 |
| 历史 | 类型化消息容器 | 跨协议投影、异源密文/签名隔离、压缩与持久事实；不借 SDK 更换 Agent 编排 |

最具区分力的客户端选型样例是：DeepSeek 明文 reasoning 且没有 summary；MiMo reasoning content 和非强度 effort；Kimi summary 且密文恒 null；GLM/MiniMax 的额外 reasoning_content；Go 必需 session Header。若库在这些真实需求上丢字段或只暴露归一化文本，它不能因为「支持 OpenAI-compatible」就接管全部 CBA 适配。

## 验证边界

已完成：复用既有方案，重新读取当前官方页面/官方 Markdown 或 HTML schema；核对上述会改变 SDK 选型、预算、角色或产品范围的事实。MiMo 页面和部分 Google Markdown 由公开 HTTP 获取，未调用推理接口。

未完成：任何真实账号权限、地区/套餐模型目录、网络/代理、工具多轮、完整异常流、取消、重启恢复及网关翻译保真体验。最终模型白名单、GLM 工具流文档冲突、百炼预算/截断规避、各未文档化目录接口应在对应厂商切片解决。资料未找到不等于服务绝对不提供，不能编造端点或做失败探测来补齐。
