# 官方接入扩展与协议选择：实施前建议

本报告记录2026-11-09的官方资料核查、CBA现状和建议范围，不是已完成实现或用户已接受的整批厂商清单。用户已选择SDK专题、明确要求支持OpenCode Go，并要求在实施前先由一个subagent核实Chat协议是否仍必要。当前动作归[STATUS](../../STATUS.md)，其他Agent的固定源码证据见[协议求证](2026-11-09-model-protocol-evidence.md)。本轮不修改生产代码、不调用真实模型、不读取凭据。随后用户已确认官方接入自动确定协议、Custom显示两格式；执行顺序及DeepSeek/MiMo后续核对统一见[渐进计划](../plans/model-provider-expansion-plan.md)。

## 问题与当前工程

需要区分三个维度：服务商/订阅接入、客户端SDK库、线上协议。用户没有感知协议选择，可以来自客户端预设，也可以来自网关翻译，不能据此判断线上没有Chat。

CBA当前`ServiceBackend`覆盖Custom、OpenAI、DeepSeek、MiMo API/Token Plan及SIWC；`ModelProtocol`只有Chat Completions/Responses。历史命名中的SDK接入由工程自己的HTTP/SSE适配发送，`genai`目前在该路径用于模型名和思考后缀辅助，并不表示每个厂商由其官方Rust客户端发送。现行责任见[模型接入架构](../../architecture/model-access.md)、[模型服务规则](../../../capabilities/model-services.md#行为规则)。扩展建议按官方服务预设理解，不预先承诺引入一批官方库或新编排框架。

原2026-11-04 Deferred方案是放宽固定SDK协议校验、沿用profile显式协议、默认不变，估计生产改动150–250行。该估计只属于原窄范围，不能套用到本次新增多厂商、Go会话元数据及原生Messages/Gemini协议。旧模型目录清理属于独立核对，不凭旧文档直接删除当前模型。旧范围、厂商限制及目录备注完整保存在[68e8ac4的Deferred基线](https://github.com/xczl-785/AgentLab/blob/68e8ac4/CodebaseAgent/docs/DEFERRED.md#sdk-双协议支持调研完成未启动)；它只用于追溯，不作为当日厂商能力保证。

## Chat是否仍需支持

建议保留现有Chat适配，同时让官方服务的日常选择继续面向provider/model，而非要求用户先判断协议。

- 本地Codex当前版本确实只支持Responses；这是有效的简化方向，但它的接入目标不能直接替代CBA的直连覆盖目标。
- OpenCode当前实现按provider及model的适配包确定格式，用户操作可以不涉及协议；详细固定源码见协议求证报告。
- OpenAI官方仍支持Chat，推荐新能力使用Responses：[迁移指南](https://developers.openai.com/api/docs/guides/migrate-to-responses)。这既不要求所有服务都走Chat，也不保证其他厂商支持相同Responses特性。
- Z.AI和MiniMax官方目前仍文档化Chat兼容调用；Google也提供Chat兼容层。即使其中某家另有其他API，也不能把“OpenAI兼容”自动解释为Responses兼容。

建议选择规则：官方provider/model预设给出经过核对的默认协议，可靠模型元数据进一步限制支持范围；保存与运行时仍保留明确协议。Custom保留明确API格式的高级配置，避免仅凭URL或模型名猜测。未知端点不自动生成支持保证，不通过HTTP失败后跨协议重发来探测；旧profile保持原协议，不批量迁移。

“UI默认选择”与“取消所有协议配置”是不同范围。本建议不要求引入auto协议枚举、删除Chat、强制所有SDK同时支持两协议，或立即新增原生Messages/Gemini。

## OpenCode Go：明确需求

以当前官方[Harnesses](https://opencode.ai/docs/console/harnesses/)和[Go指南](https://opencode.ai/docs/console/go/)为依据。新旧搜索结果存在端点差异，应采用已打开的当前Console文档，不混用旧`zen/go`端点或旧客户端包名。

当前Go服务根为`https://opencode.ai/inference/go`。官方列出Responses路径`/openai/v1/responses`、Chat路径`/openai/v1/chat/completions`、Messages及Gemini路径，并说明各API可服务Go文本模型，由网关按需翻译。因而CBA可以优先采用Responses接入Go，无需为了Go立即实现另外两种原生协议。

候选最小范围：

1. 独立Go服务身份、默认端点、API key认证和模型目录；不与按量付费Console身份/端点混合。
2. 生成默认使用Responses；目录使用文档单独列出的`https://opencode.ai/inference/go/v1/models`，不直接把生成API前缀拼上`/models`。
3. 每个对话使用稳定`x-opencode-session`，并发送CBA自己的User-Agent。主推理、压缩、reviewer和子方都需要有明确会话身份；不能只修改普通主请求后宣称Go全面接通，也不冒充其他客户端。
4. 复用已有认证存储、超时/取消、安全错误、目录缓存及冻结配置；新请求元数据由Go接入拥有，不预先建设任意Header配置平台。
5. 按官方资料和目录做字段级能力/预算投影；模型出现在目录不等于某个账号/地区已获使用权限。协议转换的工具往返、思考状态、恢复和计量需要本地wire测试及后续真实端点体验，不能由网关兼容承诺代替CBA验收。

## 新官方接入的推荐批次

优先级依据是覆盖面、现有协议复用和维护成本，不是模型效果排名或购买建议。除Go外，其余是待用户选择的候选。

| 接入 | 建议 | 协议与实际工作 |
| --- | --- | --- |
| OpenCode Go | 明确需求，第一优先 | 首选Responses；重点是专用目录、身份、UA及会话Header |
| 阿里云百炼/Qwen | 第一批候选 | 官方同时提供Chat/Responses等；先按模型和端点能力提供默认，地域及不同计费产品不能混为同一接入 |
| Z.AI/GLM | 第一批候选 | 官方Chat兼容路径可复用；国际/国内服务及Coding Plan身份分别核对后再选范围 |
| Kimi/Moonshot | 第一批候选 | 当前官方列Chat/Responses/Messages；具体端点及思考工具回传需核对，不沿用“仅Chat”的旧判断 |
| MiniMax | 第一批候选 | 官方Chat兼容可复用，但多轮工具需要保留返回的reasoning_content；不是只增加base_url |
| Anthropic/Claude | 后续原生协议批次 | 优先评估原生Messages；官方Chat兼容层缺少部分思考/缓存能力，不称完整支持 |
| Google Gemini | 后续原生协议批次 | 优先评估原生Gemini；官方建议非既有OpenAI库用户直接用Gemini API，需思考签名与工具回传专项 |

一手依据：

- [百炼文本API总览](https://help.aliyun.com/zh/model-studio/qwen-api-reference/)与[Responses参考](https://help.aliyun.com/zh/model-studio/qwen-api-via-openai-responses)：协议并列、参数差异和地域端点。
- [Z.AI Quick Start](https://docs.z.ai/guides/overview/quick-start)：官方SDK及Chat兼容HTTP示例；Coding Plan提示专用端点。
- [Kimi Quickstart](https://platform.kimi.ai/docs/get-your-api-key)：当前同时列三种API格式；不推定所有模型的字段支持完全相同。
- [MiniMax OpenAI SDK参考](https://platform.minimax.io/docs/api-reference/text-openai-api)：Chat调用及多轮工具保留完整回复/思考内容的要求。
- [Anthropic OpenAI兼容说明](https://platform.claude.com/docs/en/cli-sdks-libraries/libraries/openai-sdk)：缓存、思考、system消息投影等限制。
- [Google OpenAI兼容说明](https://ai.google.dev/gemini-api/docs/openai)：Chat兼容和原生调用建议；本轮该页面通过官方搜索返回的正文核对，直接打开因重定向/内容类型失败，不据此宣称已核对全部原生API。

## 建议的实施顺序和验收

“保留内部Chat、官方默认选协议、Custom明确格式”的产品取舍已确认；后续顺序以渐进计划为准，其余第一批候选按用户选定的厂商/产品逐个切片。原生Messages/Gemini作为后续独立能力，不让本轮基础接入膨胀为四协议重写。

每个接入沿同一检查范围：配置/身份与端点、认证不回显、目录与字段级资料、冻结运行、文本/工具流、思考续接、跨协议历史投影及恢复、取消/错误/计量。先用本地确定性HTTP/SSE证据；真实服务验证由用户选择配置、模型及调用范围后安排，本轮不自动调用。

本报告未确定每家模型的最终白名单、全部地域/套餐、精确工期或用户已购买服务；没有新增配置、依赖、Provider枚举或迁移旧profile。
