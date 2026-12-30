# SIWC 接入兼容性调查

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

本文保存 2026-10-13 对 Sign in with ChatGPT（SIWC）的外部证据、CodebaseAgent 适配差异和架构建议，不是已接受的实现方案或当前能力说明。当前动作、方案选择及启动门禁只看 [STATUS](../../STATUS.md)。初次兼容性矩阵的源码基线为共享确认修正提交 `ef909d9`；后续OpenAI API接入的实际能力由源码、契约及能力文档拥有，不据下文旧基线判断其是否完成。没有进行真实登录、账号权限验证或模型调用。

面向正式接入的交互、生产修正与切片安排另见 [连接与使用方案](siwc-connection-plan.md)；下文保留调查日期及原源码基线，不据旧矩阵推定当前未实现能力。

## 调查对象与证据

官方 [Sign in with ChatGPT DevKit](https://github.com/openai/sign-in-with-chatgpt-devkit) 静态核对到提交 `0a36fefeb913055c8c7a1a29b63d82b96b2e841a`（2026-10-07）。`@siwc/local` 是 Node.js 本地运行包，`@siwc/react` 是可选界面组件；当前包在仓库中以 private workspace 提供，没有 Rust crate。SDK 本体的账号机制不依赖 React，Paste Perfect 示例的 macOS 要求不能被当作整个 SDK 的平台要求。Windows 集成需提供自己的 OS 凭据保护适配。

SIWC 在浏览器完成 ChatGPT 登录和授权后取得 OAuth token，调用公开的 `https://api.openai.com/v1/responses`。它不读取用户在 ChatGPT 中的原有对话。已登录、已获准使用订阅额度、模型可用和请求成功是不同状态；是否实际获准需要具体连接验证。

关键官方来源：

- [概览](https://developers.openai.com/siwc/token-sharing-open-source)、[注册与登录](https://developers.openai.com/siwc/token-sharing-open-source/sign-in)：host ID、动态 client 注册、PKCE、state、nonce、ID token 验证和权限检查。
- [账号与会话](https://developers.openai.com/siwc/token-sharing-open-source/profiles-and-sessions)、[Token 参考](https://developers.openai.com/siwc/token-sharing-open-source/token-reference)：注册隔离、刷新轮换、注销；访问 token 一小时有效，刷新返回替换 token。
- [模型与推理](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference)、[预览限制](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations)：模型 slug、Responses 端点、请求限制与工具格式。
- [错误恢复](https://developers.openai.com/siwc/token-sharing-open-source/errors-and-recovery)、[界面要求](https://developers.openai.com/siwc/ui-ux-guidelines)：额度、权限、刷新错误及额度管理入口。
- [Responses 思考状态](https://developers.openai.com/api/docs/guides/reasoning)、[函数工具命名空间](https://developers.openai.com/api/docs/guides/function-calling)：无服务端存储时的状态回传与工具声明。

DevKit 使用 [Noncommercial License v1.0](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/LICENSE)，不是通用 MIT/Apache 授权；复制或修改分发须保留其要求的许可和来源信息。服务资格与代码许可是两项独立条件。

## 实际不兼容处

| 领域 | 当前事实 | SIWC 差异及需要补充的责任 |
| --- | --- | --- |
| SDK 接入边界 | `ProductionModel` 用直接枚举适配 Custom 或 genai SDK；两者都实现 `Model` | 官方 Node SDK 不能直接当 Cargo 依赖。若复用官方 SDK，需要受控 Node 辅助进程和 Rust Model 适配；不能借 Codex app-server 替换本工程要学习的 Harness |
| 推理接口 | Agent 需要 ToolSpec、完整助手状态、有序工具批次和 TokenUsage | 官方DevKit `StreamResponseOptions` 只接收文字消息/指令，`streamResponse` 只返回 `{text}`，不暴露 tools、function_call_output、完整 completed output 或 usage。这是该便利封装的缺口，不是SIWC通道缺少函数工具；可采用独立授权连接与普通Responses SDK，或社区完整适配，不必重写仓库工具执行系统 |
| 认证 | `Authentication` 只有 none、环境 Bearer 和本机凭据引用；`ModelSnapshot` 解析一次凭据后克隆给主模型与压缩模型 | 需要保存 host ID、每份注册的 client ID、已验证身份、权限和可续期 token 集。冻结应绑定模型设置及账号注册身份，不能永久冻结短期 access token；每次请求可更新同一身份的 token，不能悄悄切换账号 |
| 配置界面 | SDK 入口默认只输入 API key，保存后后台取得目录 | SIWC 需要登录、取消、选择已保存注册、重新授权、注销与额度管理入口；登录成功但未授权额度时不开放生成。账号连接与模型 profile 不应共用名称或状态所有者 |
| 模型目录 | `model_catalog::parse` 已接受 `data/models` 数组，但成员必须含有效 `id`；补齐 SDK profile 默认采用 Chat | SIWC 成员使用 `slug`，展示用 `display_name`，仅列出 `visibility=list` 并保留服务顺序。须专项解析和 Responses profile 初始化，不能以官网模型名单增加本账号权限。SDK 公开模型类型只有 slug/名称，不能从中推定真实窗口/思考能力 |
| 模型适用性 | `ModelMetadata::applicability` 将 Chat 支持列为文本 Agent 必需条件 | 适用性应核对选定协议所需能力，不能将 Responses 专用模型视为“不适用”；保留文本、函数工具和未知证据的独立判断 |
| 缓存身份 | `model_memory::catalog_scope` 把 Bearer token 本身加入指纹 | SIWC 正常续期会改变 token，沿用此规则会使目录、最后模型及偏好不断失效。须用经过验证的注册/账号/工作空间作用域及权限版本绑定，token 轮换不改变同一身份；换账号、撤销或权限变化仍需拒绝旧结果 |
| 请求参数 | Responses 总是发送 `max_output_tokens`，工具是顶层裸 function 数组 | SIWC 预览禁止 `max_output_tokens` 等参数；要求 namespace 内函数或 `additional_tools`。应增加 SIWC 请求策略，保留普通 Custom Responses 的有效参数；继续使用 stream=true、store=false、instructions 和本地 input 历史 |
| 输出预算 | profile 最大输出既参与请求参数，也参与本地预留/压缩准入 | SIWC 不能把该值发成服务端输出上限。须明确本地预留与远端可控输出是不同能力，确定是否采用本地中止边界及其局限；不能静默省略参数后仍声称服务端按配置限长。现有 byte/token 输入保护仍有价值 |
| 工具标识与结果 | `call_id` 因果匹配已存在，但 Responses 转换经过 Chat 中间表示 | namespace 声明、输出工具身份和后续回传需完整对应，不能丢 namespace 或猜测工具名。SIWC adapter 可映射固定仓库工具集合，Registry 和执行策略继续由现有 owner 管理 |
| 思考与助手状态 | Responses 强制 effort=none，拒绝 reasoning 事件及 encrypted_content；`ReasoningState` 只表示 DeepSeek/MiMo 文字 | 若支持 Responses 思考，必须保存有序、可回放的 reasoning/output items，包括不透明加密内容和必要助手元数据。不能当成可读思考字符串，也不能忽略后继续调用。需要调整 History、Thread 序列化、恢复准入、计量和跨模型切换 |
| 自动压缩 | 达阈值后摘要替换整个当前模型历史，checkpoint 不制造旧思考状态 | 官方工具循环建议保留当前用户消息至工具输出之间的相关 items。需要明确活动工具链与 checkpoint 的兼容边界，验证摘要后能否合法继续；不能假定旧文字摘要替换规则天然适用于 Responses 思考 |
| 错误和重试 | 安全错误事实仅保留 HTTP 状态/transport；Responses 流内失败统一成为协议失败 | 订阅额度耗尽、无额度权限、临时额度检查不可用等需要白名单错误类别与不同恢复动作；错误可能在 HTTP 200 的 SSE 中出现。不要透传 body/message，不把需要重新登录或调整额度的失败反复自动重试，也不自动改计费方式 |

源码导航：

- [接入类型与认证](../../../src/app_config.rs)：`ServiceBackend`、`Authentication`、`ResolvedModel::model_config_with_credentials`。
- [模型接入分发](../../../src/model/production.rs)：`ProductionModelConfig`、`ProductionModel`；[模型快照](../../../src/model_runtime.rs)：`ModelSnapshot::prepare_with_credentials`、`SessionFactory::assemble`。
- [目录](../../../src/model_catalog.rs)：`CatalogScope`、`parse`；[缓存](../../../src/model_memory.rs)：`catalog_scope`、`preference_scope`；[适用性](../../../src/model_metadata.rs)：`ModelMetadata::applicability`。
- [请求与流解析](../../../src/model/responses.rs)：`request_body`、`ResponseTurn::push/complete`、`validate_item_type`。
- [历史状态](../../../src/history/mod.rs)：`ReasoningState`、`AssistantState`；[持久事实](../../../src/thread_store.rs)：`ThreadEvent::FunctionCallBatch/AssistantMessage`；[Chat 转换](../../../src/model/chat.rs)：现有计量与响应映射。
- [接入管理](../../../src/model_management.rs)、[Provider 页面](../../../src/tui/provider_configuration.rs)、[模型选择](../../../src/tui/model_selector.rs)、[安全诊断](../../../src/access_diagnostics.rs)、[安全事实](../../../src/model/failure_facts.rs)。

SDK 关键证据（固定版本）：[公开类型](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/packages/local/src/types.ts)、[推理便利接口](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/packages/local/src/responses.ts)、[账号运行时](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/packages/local/src/index.ts)、[模型发现](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/packages/local/src/models.ts)、[存储边界](https://github.com/openai/sign-in-with-chatgpt-devkit/blob/0a36fefeb913055c8c7a1a29b63d82b96b2e841a/docs/security.md)。

## OpenCode与社区封装的补充核对

OpenCode 当前开发分支静态核对到 `044d8b7d2e5dceef7adc6e620e53e70707b88951`，源码保留两种不同的账号路径：

- [旧Codex账号登录](https://github.com/anomalyco/opencode/blob/044d8b7d2e5dceef7adc6e620e53e70707b88951/packages/core/src/plugin/provider/openai.ts)：固定Codex client ID，浏览器/设备登录后将请求导向 `chatgpt.com/backend-api/codex`，附加账号头；这是用户记忆中的早期订阅接入路径。
- [正式SIWC](https://github.com/anomalyco/opencode/blob/044d8b7d2e5dceef7adc6e620e53e70707b88951/packages/core/src/plugin/provider/chatgpt.ts)：动态client注册、host ID及`chatgpt.tokens.use.direct`，使用公开`api.openai.com/v1`，复用现有模型接口并调整请求、重试、模型与压缩策略。发现这份实现不等于所有目录策略或账号场景已替本工程验证。

两条路径同样表现为“登录ChatGPT后使用模型”，但注册身份、授权范围、端点和模型权限不能直接互换。官方SIWC文档明确要求其grant走公开Responses，不能把它送到旧Codex后端。旧路径是另一种接入参考，不是正式SIWC的透明替代。

已发现以下社区封装，均只静态核对，未安装、运行或以真实账号验收：

| 候选 | 已确认的封装范围 | 对本工程的边界 |
| --- | --- | --- |
| [Pi模型SDK](https://github.com/earendil-works/pi/tree/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai) | 独立模型库提供正式SIWC OAuth登录/刷新，并复用OpenAI Responses工具、状态与usage转换；另保留legacy Codex路径。测试覆盖SIWC禁用参数 | TypeScript/Node候选，授权/推理分离值得复用或借鉴；不能只因有测试便声明完整满足本工程安全、命名空间和恢复契约 |
| [TanStack AI](https://tanstack.com/ai/latest/docs/adapters/openai#sign-in-with-chatgpt-byok) | `@tanstack/ai-openai/siwc`提供注册/回调/保存/刷新，凭据交给普通OpenAI adapter；框架另有完整工具定义及执行封装。源码核对到b8c68a8 | 更偏Web/TypeScript应用，其浏览器BYOK/passkey存储边界与本地Rust TUI不同；不为登录而移交本工程Agent循环 |
| [ChatGPT Plan SDK](https://github.com/Elijah-J/chatgpt-plan-sdk) | Python Responses封装，完整输出回放、用量、目录、刷新，提供本地函数工具往返示例 | Python 3.13与POSIX要求，不实现首次登录，不直接适合当前Windows Rust工程；说明SIWC协议并非Node专属 |

工具责任须分开：模型SDK可以封装工具定义序列化、function_call解析及结果回传；实际读取本地仓库、权限检查、调度和决定下一次模型请求，普通DeepSeek/MiMo/OpenAI接入也一直由CodebaseAgent拥有。更高层框架可以连执行循环一起封装，但那是引入另一个Harness的选择，不是SIWC必要条件。

### 社区候选的选型结论与已见缺口

2026-10-13再次核对作者当前源码与npm已发布版本：Pi AI为`@earendil-works/pi-ai` 1.2.0（Node >=22.19.0，MIT），TanStack OpenAI adapter为`@tanstack/ai-openai` 0.29.1（MIT）；源码提交仍分别为`7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6`与`b8c68a867fcb59b323b98e3ee8fd41ff00a828a8`。没有安装、执行或真实登录候选库。

Pi AI最贴近本地Agent模型接入，可配置本应用`agentName`并注入持久CredentialStore；正式OpenAI授权与旧Codex OAuth已经分开。不过[其登录实现](https://github.com/earendil-works/pi/blob/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai/src/auth/oauth/openai-chatgpt.ts)每次login仍以`dynamic_agent_client`开始新注册，ID token仅检查存在，没有完整签名/nonce身份验证；固定1455回调端口，凭据保护由调用方提供。它是首选评估基础，不是符合本工程全部授权生命周期要求的即插即用替代。引入当前Rust工程仍需Node辅助进程；可比较仅复用授权部分与原生Rust授权实现，推理和工具循环继续由既有owner处理。

TanStack更适合浏览器应用：[SIWC模块](https://github.com/TanStack/ai/blob/b8c68a867fcb59b323b98e3ee8fd41ff00a828a8/packages/ai-openai/src/siwc.ts)保存issued client ID供再次登录使用，但依赖浏览器local/session storage及BYOK keyring；ID token校验为解码claims检查issuer/audience/nonce，没有签名验证。当前官方本地授权文档的受保护存储、完整身份验证、轮换与注销责任仍须核对补齐，不直接用于Windows Rust TUI。

本次没有找到足够成熟且可直接推荐的原生Rust正式SIWC社区封装；搜索结果不构成其不存在的证明。Python候选因POSIX和缺少首次登录退出本工程首选。推荐先将Pi AI作为社区评估对象；是否接受Node辅助进程及需补齐的授权生命周期，仍是未接受的实现选择，不启动代码接入。

### Pi包关系、代码量与原生Rust方案

Pi仓库同时提供独立应用和基础库：`packages/coding-agent`是Pi CLI，`packages/agent`是Agent循环及状态库，`packages/ai`是独立发布的`@earendil-works/pi-ai`多厂商模型/认证库。只参考或使用Pi AI不要求运行Pi应用；其Agent循环也不是本工程要引入的依赖。

按上述固定提交，直接读取作者源码zip到内存，统计`.ts/.tsx`物理行（含空行和注释，不含node_modules及JSON目录数据）：

| 范围 | 文件/物理行 | 含义 |
| --- | --- | --- |
| `packages/ai/src` | 200文件、27,420行 | 整个多厂商模型库；不是本次移植范围 |
| `packages/ai/test` | 177文件、43,664行 | 全库测试；不是SIWC专项测试数 |
| `auth/oauth/openai-chatgpt.ts` | 309行 | 正式SIWC注册、回调、换token、刷新及授权返回；不代表完整可靠接入成本 |
| 上项加`pkce.ts`与`utils/oauth-page.ts` | 452行 | 加两个直接辅助模块；仍依赖全库认证类型与调用方凭据存储 |
| `api/openai-responses.ts`与`openai-responses-shared.ts` | 1,228行 | 普通Responses调用及消息/工具/流转换，包含其他用途，不能全算成SIWC代码 |

**针对当前Rust工程，原生SIWC授权连接具有较高可行性。** 以官方协议为准，参考Pi正常流程，用成熟OIDC库处理签名、nonce、PKCE等机制（例如[openidconnect](https://docs.rs/openidconnect/latest/openidconnect/)），不逐行复制Pi现有缺口。HTTP、异步及Windows凭据保护可复用现有设施；本工程继续拥有固定账号注册、刷新轮换、撤销、UI及请求结果的接受条件。依赖具体版本与自定义动态client callback的兼容性仍需切片验证；没有添加Cargo依赖。

范围分成三类：登录/回调/授权验证属于中等复杂度；轮换刷新、跨进程互斥、取消后保存有效替换token、账号切换/撤销属于较高复杂度；SIWC目录、请求参数、工具namespace与额度错误以及UI接入属于中等复杂度。当前API工作已提供Responses基础，仍不能直接替换Bearer后宣称完成。模型快照目前冻结短期Bearer、缓存以其内容作指纹，须改为绑定稳定注册并在请求时取得其有效token；主模型与压缩模型不能随全局账号切换。

规模判断是一个专项接入，粗估新增/调整生产代码约1,500–3,000行、专项测试另计。这是实现前工程估计，不是测量结果或交付承诺，假设首轮只覆盖Windows本地正式SIWC和接受关闭思考的账号模型；完整Responses思考/不透明状态、压缩兼容及其他平台不在该估计内。若账号模型不接受关闭思考，需要重新界定首轮范围。

若用户决定避免Node辅助进程，建议优先原生Rust授权连接加现有Responses适配，Pi作为流程参考；整库Rust移植会重复已有模型和Harness能力，成本与本次目标不匹配。此推荐是本轮可行性分析，尚未被接受为启动实现的决定。

## 架构建议与可行替代

本工程的验证主体是 Agent Harness：Turn/Step、Call/Output 因果、工具安全、取消/重试和持久恢复继续由 Rust 工程拥有。OAuth 登录、身份验证和 token 轮换是接入基础设施，可以委托 SDK，但其状态必须通过明确边界反映到当前账号绑定和请求结果。

**优先分开授权连接与推理SDK，评估复用普通OpenAI Responses adapter。** 官方[模型推理文档](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference)直接给出以OAuth access token作为普通OpenAI SDK bearer的示例；不是必须调用官方DevKit的文字便利接口。SIWC owner提供可续期、绑定稳定注册的授权，推理适配器处理SIWC专用参数与工具格式；主模型/压缩仍使用同一注册绑定，History、工具权限和循环留在Rust。现有genai OpenAIResp的SIWC参数、namespace及状态覆盖需在实际API切片完成后核对，不能仅根据API工具测试通过便宣称SIWC也通过。

如果选择官方DevKit或社区Node模型库，可以使用受控辅助进程：Rust与辅助进程通过私有管道交换有界请求和结构化结果，UI只接收安全连接状态；一次Model调用只返回最终文本或完整工具批次及对应附属状态/usage，再由Agent决定下一步。辅助进程不运行仓库工具、不持有研究History、不循环调用模型。是否选择Node取决于封装适配度和部署成本，不是SIWC协议的固有要求。

官方DevKit SDK 当前没有公开的“取得已刷新 token”或任意认证请求接口；因此只使用其公开接口不能做到“SDK 登录、Rust 直接发工具请求”。应增加受控的认证请求扩展或维护标明来源的局部 SDK 修改，并补充完整 Responses 输入/输出契约。不要读取或解析 SDK 私有加密文件来绕过其 owner。Windows OS 加密适配、Node 分发、管道取消和进程退出是这条路线的实际成本。

现有 SDK 将请求取消与 token 轮换区分：轮换开始后即使原请求取消，也先保存唯一有效的替换 token；验证暂时不可用时保留 pending rotation，后续恢复验证，不能重用已消耗的刷新 token。Rust 不应因一次 Turn 取消而强杀辅助进程、丢弃轮换结果。SDK 的固定生成/登录/刷新期限与 Agent 的整体请求期限也需明确组合；普通模型重试仍由 Agent 决定，SDK 当前推理客户端 maxRetries=0 可保留。

**可行替代是按官方协议提供原生 Rust 授权连接，再复用Responses adapter。** 这样无需Node，但需要承担OAuth/OIDC、安全存储、跨进程刷新互斥、轮换恢复和注销实现。应复用成熟基础设施，不自行发明密码学。社区薄封装、官方DevKit与原生授权实现应按身份验证、刷新恢复、Windows支持及可替换性比较；不再以官方DevKit的窄接口推导“必须扩展它、必须采用Node”的结论。

Codex app-server 不是本项目的推荐承载方式：它会带入另一个 Harness 所有者，并违反既定的不依赖 Codex 运行时边界。官方支持该路径是外部可行性事实，不代表它符合本工程目标。

## 尚未作出的产品决定与验证边界

需要决定采用哪种授权连接实现或社区封装，以及首轮是否包含完整Responses思考。可先复用普通OpenAI SDK，再分别验证SIWC请求策略和授权生命周期；官方DevKit不是唯一封装。若首轮限定关闭思考，仍须证明所选账号模型接受该策略；不能据SDK简单问答示例宣称全部模型或思考工具链可用。输出上限不可发送的语义，需要确定本地预留/停止规则和界面说明。

这些选择之外的字段映射、专用目录解析、错误白名单和已有保护的回归，可以在已确认切片内由 Agent 完成，不需要逐个字段批准。账号切换、注销、授权失败后的行为及思考历史/压缩边界属于需要学习者理解的控制语义。

后续验证应包含：模拟浏览器回调与身份错误；token 轮换并发、取消及验证暂不可用恢复；目录 slug/visibility 与身份隔离；SIWC 请求不带禁用参数且使用合法工具格式；完整工具批次/usage/不透明状态回传；HTTP/SSE 额度失败；同 Thread 恢复、跨模型拒绝与活动链压缩。真实登录与小样本工具闭环另用选定的 ChatGPT 连接验证，不以文档或本地替身代替真实资格结果。

本调查没有安装或运行 SDK、没有修改产品依赖或源码，也没有从任何现有账号提取凭据。研究缓存位于已忽略的 target 目录，正式记录只引用公开来源与本工程相对路径。
