# Chat Completions 是否仍需支持：实施前求证

本文回答用户在其他Agent中没有感知Chat/Responses选择，是否说明CBA可以移除Chat，以及接入方式应如何简化。本轮仅调查和提出建议，未修改协议代码、未访问凭据、未调用真实模型。用户随后已确认官方接入自动确定协议、Custom保留显式两格式；后续执行顺序见[渐进计划](../plans/model-provider-expansion-plan.md)。当前动作归[STATUS](../../STATUS.md)，现行规则归[模型服务规则](../../../capabilities/model-services.md#行为规则)和[模型协议规则](../../../capabilities/model-protocols.md#行为规则)。

调查日期：2026-11-09。Codex为本机`D:\Program\codex`提交`013972416711fafcc05fee618d42d22d1a4e3c7c`；OpenCode为官方仓库dev提交`30c90b7a19e099a46ca654497928d5be2eaac9c6`（提交日期2026-11-09）。未编译或运行参考仓库。OpenCode本机目录不存在，使用固定提交原始源码和当日官方文档；不把搜索索引中的旧版页面当作当前源码。

## 结论

用户没有看到协议选择，可以由三种不同机制产生：产品预先选好了协议；模型/provider目录携带了协议适配器；网关为客户端翻译协议。这三种都不等于网络上不再有Chat Completions。

本地Codex确实已经移除Chat wire API，限定Responses。当前OpenCode仍有Chat、Responses、Anthropic Messages和Gemini等原生适配器，通过provider/model的package隐含选择；Custom也有显式选择格式的入口。OpenCode Console/Go则另提供跨协议翻译，因此一个只会Responses的客户端也能经该网关调用其他原生协议模型。

对CBA的建议是：保留已有Chat作为直连兼容能力，优先消除普通官方接入中不必要的手动协议选择；不把“所有SDK都暴露双协议”或“全部改Responses”当成既定方案。若产品目标改为仅支持Responses端点及翻译网关，可以另行评估移除Chat，但这会改变当前直连和Custom范围，不是机械清理。

## 先区分四个概念

| 概念 | 含义 | 是否等同Chat/Responses |
| --- | --- | --- |
| 厂商/服务接入 | OpenAI、Anthropic、DeepSeek或聚合网关及其认证、目录、能力 | 否 |
| SDK/运行库 | 某语言的客户端库，或软件中的provider适配包 | 否，同一个库可以实现多种协议 |
| 线协议 | 请求路径、消息格式、流事件、工具调用和思考状态的编码规则 | 是本次比较对象 |
| 产品交互 | 用户选择provider/model，或在高级配置中选择格式 | 可以隐藏线协议，但不能省略实际编码 |

界面中的“chat模型”也可能只是可用于会话的模型类型，不代表使用`/chat/completions`。OpenCode当前[Models配置字段](https://opencode.ai/docs/providers/#models)中的`type: chat`属于这种产品分类。

CBA当前[协议架构](../../architecture/model-protocols.md#production-adapters)还明确：名为SDK的固定接入，生产推理HTTP由自有`sdk_stream`承接，genai仅保留转换类型。因此新增“官方SDK支持”应先明确是新增官方厂商接入，还是确实采用某语言的官方库，不能混为一项工作。

## Codex：选择Responses并明确拒绝旧Chat配置

固定提交的`codex-rs/model-provider-info/src/lib.rs`：

- 100—102行定义旧`chat`和`ollama-chat`已移除的错误提示。
- 107—111行的`WireApi`只有`Responses`，且为默认值。
- 122—132行反序列化仅接受`responses`，`chat`返回明确错误，不自动探测或迁移后重试。
- 164—166行，provider的`wire_api`缺省采用上述默认值。
- 682—686行，Ollama与LM Studio内建接入也装配Responses。
- `codex-rs/core/src/client.rs:2376`的wire分发只有Responses分支。

这是对用户疑问的重要反证：不能说所有Agent为了兼容都保留Chat。Codex选择了更窄的线协议范围，兼容端点需要提供Responses，或由网关翻译。源码只证明当前支持范围，不证明任何任意Chat端点都能直接接入Codex。

本机证据：[provider定义](D:/Program/codex/codex-rs/model-provider-info/src/lib.rs:100)、[请求分发](D:/Program/codex/codex-rs/core/src/client.rs:2376)。本报告未据源码错误字符串中的外部讨论推断更广的迁移动机。

## OpenCode：内建默认和package承载协议选择

### 当前源码事实

以下链接固定到所核对提交，路径是当前`packages/ai`，不是搜索结果中仍可见的旧`packages/llm`：

| 接入包 | 源码行为 |
| --- | --- |
| OpenAI默认包 | 同时构造Responses和Chat；默认`model`指向Responses，`model()`显式调用Responses |
| OpenAI `/chat` 包 | 导出`chatModel`作为`model` |
| OpenAI-compatible默认包 | 只有OpenAI-compatible Chat route |
| Anthropic原生包 | 只有Anthropic Messages route，认证及默认端点按厂商装配 |

证据：

- [OpenAI默认及两种工厂](https://github.com/anomalyco/opencode/blob/30c90b7a19e099a46ca654497928d5be2eaac9c6/packages/ai/src/providers/openai.ts#L99)：103—109行分别构造两种模型，130—139行默认`model: responses`，170—179行分别导出Responses和Chat工厂。
- [OpenAI Chat入口](https://github.com/anomalyco/opencode/blob/30c90b7a19e099a46ca654497928d5be2eaac9c6/packages/ai/src/providers/openai/chat.ts#L1)。
- [兼容Chat包](https://github.com/anomalyco/opencode/blob/30c90b7a19e099a46ca654497928d5be2eaac9c6/packages/ai/src/providers/openai-compatible.ts#L32)：32—47行绑定单一Chat route。
- [Anthropic包](https://github.com/anomalyco/opencode/blob/30c90b7a19e099a46ca654497928d5be2eaac9c6/packages/ai/src/providers/anthropic.ts#L14)：14行路由及34—44行默认端点和模型工厂。
- [核心provider装配](https://github.com/anomalyco/opencode/blob/30c90b7a19e099a46ca654497928d5be2eaac9c6/packages/core/src/provider.ts#L131)：内建包分别注册；460行以`model.package ?? provider.package`确定模型采用的运行包。

因此，选择provider/model就可能已经选中了格式；无需每次在界面选择Chat或Responses。但Custom配置仍然需要知道目标端点的格式，并通过合适package表达。当前检查的工厂和核心装配路径是确定性选择；未发现生成HTTP失败后自动Chat↔Responses切换的分支。此结论不覆盖未核对的第三方插件。

### 官方产品文档

当前[Providers文档](https://opencode.ai/docs/providers/#packages)列出独立的OpenAI、OpenAI Chat、OpenAI Responses、compatible、compatible Responses、Anthropic及Google等package；[模型配置](https://opencode.ai/docs/providers/#models)允许模型覆盖provider级package。默认Custom示例使用OpenAI-compatible包。

当前[Console providers](https://opencode.ai/docs/console/providers/)也明确让Custom选择Chat Completions、Responses、Anthropic Compatible或Google Generative AI格式。因此“其他软件的Custom完全不存在协议选择”不能概括为事实；有时选择藏在运行包、格式字段或已有目录元信息中。

源码与文档共同支持：隐藏协议选择是一种可以采用的交互简化，并不是后台自动识别任意端点的证据。

## 网关翻译：OpenCode Go与直连厂商是两条路径

当日[Console Harnesses](https://opencode.ai/docs/console/harnesses/#base-urls)文档给出的Go base为`https://opencode.ai/inference/go`，并列Responses、Chat Completions、Anthropic Messages和Gemini入口。每个付费/Go文本模型都可以从这些入口调用：匹配模型原生API时直达，否则网关翻译。会话路由要求稳定session ID，Go要求发送。

因此，CBA支持Go不构成必须保留Chat的理由：仅Responses也能走当前Go网关。反过来，这也不能证明某个厂商的直连API支持Responses；网关承担的转换责任不能转嫁成客户端对任意端点的能力声明。响应格式转换对思考、工具、缓存等语义的保留情况仍应按具体网关协议验证，不能只凭“文本模型可调用”推断所有扩展无损。

本轮搜索还能看到旧`/zen/go`及旧`@ai-sdk/*`资料；当前官方文档和固定源码已经采用新的网关路径及`@opencode/ai/*`。接入实现应以选定文档版本为准，不把旧端点与新header要求拼成一个配置。Go认证、会话header、目录和套餐限制由主Agent的独立调查承接，本报告不重复设计。

## 对CBA的建议及最小决策

### 建议保留Chat，但从日常选择中收起协议细节

1. 官方接入先按已核对的provider/model能力选定一个默认协议；普通用户选择服务与模型即可。OpenAI可以默认Responses，其他厂商按其实际端点和本地适配能力确定。
2. 原生Anthropic Messages、Google Gemini等是另外的协议族，不能当作OpenAI Chat或Responses的别名。若采用网关兼容入口，应明确记录网关责任和能力限制。
3. Custom保留高级的明确格式选择及可保存覆盖；地址本身通常不能证明格式。可有合理默认，但不能把未知能力当已支持。
4. 不因一次404、认证失败、限流或流解析失败，自动改协议重新发送。错误并不唯一指向协议，跨协议重发还会影响思考回放、工具身份、缓存和请求计量；当前用户未授权该控制面变化。
5. 目录或provider元信息能可靠选择时优先使用该证据；未知时明确未知。先不建设通用协议探测器或自动路由平台。
6. 旧Chat配置及其历史回放保持可用，除非用户明确选择收缩产品范围。CBA已经有DeepSeek/MiMo Chat和Custom Chat消费者；外部Responses端点可用不代表现有profile可无损自动迁移。

### 若希望移除Chat，必须先满足的范围变化

需要列出实际目标provider及模型，证明它们都可经Responses直连或经用户接受的翻译网关工作；同时确定旧profile迁移、思考与工具历史投影、使用成本及直接接入能力的变化。在这些前提未成立时，删除已有Chat无法由“用户没看见协议选择”推出。

本轮更适合把原“SDK双协议支持”重新表述为“官方接入默认协议与能力路由、Custom高级覆盖”。是否每个SDK都开放两种协议，不应成为形式目标。新增provider列表和Go必须支持的事实由用户决定；具体批次和旧配置升级由[渐进计划](../plans/model-provider-expansion-plan.md)承接；协议选择方式不再作为未决问题。

## 证据限制

本轮核对了两套Agent的明确实现和当前官方文档，没有穷举所有Agent、运行参考测试、发送付费请求或证明服务端完整兼容。没有从模型名称猜测全部协议能力，也没有把网页成功或目录存在当成工具闭环成功。现阶段证据足以决定：先简化协议选择的产品表达，不能仅凭无感使用推断Chat可删除；实施范围应在该结论基础上重新整理。
