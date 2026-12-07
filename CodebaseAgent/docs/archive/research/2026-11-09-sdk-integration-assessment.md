# SDK与厂商接入完整评估

评估日期：2026-11-09。用户要求先探清情况再开始；本文只记录选型、影响面和实施建议，不代表功能已经支持。当前状态见[STATUS](../STATUS.md)，后续实施入口见[渐进计划](../practice/model-provider-expansion-plan.md)。

证据分为本仓源码、固定版本客户端源码和当日厂商官方文档；没有安装生产依赖、修改生产代码、迁移配置或调用真实模型。客户端运行行为尚未通过本地集成夹具或真实端点证明，文中的工作量为相对估计，不沿用旧窄范围的150–250行估算。

## 要解决的问题与责任边界

目标是降低每新增一家服务的重复劳动，同时保留完整文本Agent能力。用户已经确认：官方服务入口自动选择已核实协议，Custom保留Chat/Responses选项，Go必须支持；不因本次评估重新决定这些行为。

需要分开三个概念：服务入口预设决定端点、认证和模型资料；客户端库提供请求类型、HTTP和流解码；线上协议约束实际消息、工具和思考。统一协议能共享大部分代码，但不保证不同厂商支持相同参数和历史语义。客户端库也不能替CBA决定历史、权限和恢复。

主要设计范式继续是显式服务枚举加协议适配组合。厂商差异是变化维度，HTTP载体是可替换实现，Agent循环和持久事实是上层边界。没有证据需要新增通用插件注册、回调平台或另一套Agent框架。

## CBA源码基线与可替换范围

当前锁定`genai 0.6.5`、`reqwest 0.13.4`，Rust edition 2024。`Cargo.toml`中的`genai = "0.6"`并不表示请求仍由genai客户端执行。实际固定服务链路是`SdkModel → sdk_stream → reqwest → chat_wire / responses-protocol → AssistantState`。

| 责任 | 当前owner与证据 | 引入SDK后的处置 |
| --- | --- | --- |
| 模型名与Chat中间数据 | `model/sdk_stream.rs`的ModelName/ReasoningEffort；`chat.rs`、`chat_wire.rs`的genai消息、工具及Usage类型 | 可以替换，但须实际减少中间转换；不为清理依赖顺带重写全部Chat |
| HTTP、认证及错误映射 | `SdkModel::new`、`sdk_stream::send`；`http_client.rs`拥有Windows系统代理、环境覆盖和绕过规则 | 候选库须沿用同一HTTP策略；可替换发送器和部分错误解码，CBA错误隐私与重试分类仍需映射 |
| 请求构造与厂商差异 | `sdk_stream::request_body`、`chat_wire::request_body`、`responses::configured_request_body` | 协议公共编码可复用；厂商字段、角色、思考开关和预算不能交给一个通用默认决定 |
| 流解码与完成判据 | `chat_wire::SseDecoder/StreamTurn`、`responses::read_stream_with_scope`、独立`responses-protocol::Session` | SDK可提供JSON事件入口；保留完整终态、工具批次和思考事实验证。现有校验有缺口时精确修正，不为保持旧实现而拒绝合法兼容格式 |
| 历史与续接 | `history_projection.rs`、`ResponsesReplyState`、`accept_responses_reply` | CBA继续拥有；库的统一聊天响应不能直接取代已保存的有序原生事实 |
| 冻结运行配置与会话 | `model_runtime::ModelSnapshot/SessionFactory`；主方、子方、压缩和reviewer共同使用模型服务 | SDK不得每轮重新读取凭据或全局配置；Go身份必须覆盖所有调用方 |
| 工具执行、取消、重试和持久化 | Agent、Thread store；`approvals/model_reviewer.rs::PolicyModel`已有最多两次临时错误重试 | 保持CBA所有权；SDK隐藏重试必须关闭，避免叠加调用。替换库不等于替换Agent循环 |
| 模型目录及能力 | `model_catalog/model_metadata/model_capabilities/model_budget` | 保留独立owner；通用SDK的`models.list`不能替代厂商丰富资料、产品边界或账号权限 |

真正需要保护的是可观察结果：中断不变成成功、完整工具批次才可执行、Call/Output配对、明文和密文不静默丢失、异源密文不串用、历史可恢复、错误不泄露响应正文、网络与重试次数由宿主控制。不是要求新库复制所有旧类名或内部流程。

本仓`SseDecoder`目前主要取`data:`，忽略`event:`及心跳；不能以其他库忽略这两项为由否定它。Chat读取器明确要求`[DONE]`和finish_reason；Responses依靠JSON中的完整终态和一致性。应分别判断，不能混用完成规则。

现有相关夹具包括`model/responses_wire_tests.rs`、`responses-protocol/tests/native_session.rs`和`tests/responses_state.rs`，覆盖缺失终态、分片与终态矛盾、多工具、done密文、原生保存和作用域。这些是后续接线验证的复用入口，本次没有重新运行，也不据测试名称宣称新客户端已通过。

## 现有实现中必须正视的缺口

1. `app_config`仍以固定服务的旧默认协议校验已有profile，不能只改一个默认值就完成Responses支持。
2. `responses.rs`给有root身份的请求加`prompt_cache_key`，开启思考时加`include: reasoning.encrypted_content`。这是OpenAI能力假设，不能套给所有Responses服务。
3. `history_projection.rs`把压缩摘要和Host更新投影成`developer`；DeepSeek将该角色当user。必须明确保持这些宿主信息的语义，不能只消除HTTP报错。
4. `ResponsesReplyState::new`当前要求reasoning存在summary，虽然也能保存reasoning_text content。厂商合法省略summary的格式需要精确支持；不要补一个假summary持久化成服务返回事实。
5. Go要求稳定会话Header，但reviewer的`PolicyModel`会新建ModelRequest，没有转带cache_root_thread_id。Go身份不能只在主请求按这个字段临时补Header；须明确运行上下文的传递和子方分组语义。
6. `sdk_stream`保留了一些genai旧wire行为，例如按模型名前缀处理预算字段及后缀effort。扩展时应核对真实消费处；不能把这些历史默认扩散到新厂商。

这些缺口属于CBA与服务之间的语义接线。采用SDK可以减少载体代码，不能自动消除它们。

## 为什么不直接全部使用官方SDK

CBA是Rust工程。[OpenAI的SDK目录](https://developers.openai.com/api/docs/libraries)将async-openai放在社区库；[Anthropic官方客户端目录](https://platform.claude.com/docs/en/cli-sdks-libraries/overview)没有Rust；[Google官方集成指南](https://ai.google.dev/gemini-api/docs/partner-integration?hl=zh-cn)明确把Rust列为官方SDK未覆盖语言。这不是“SDK没用”，而是目前不存在一批可直接加入Cargo、同时满足这些厂商的官方Rust客户端。

可以用官方Python/TypeScript SDK包一层服务或子进程，但会新增运行时、打包、IPC、取消与错误传递、双层依赖升级责任。对当前文本Agent接入任务，尚无证据表明收益超过这个成本。若将来某家独有能力只有官方库提供，再单独评估；不为当前兼容REST调用先增加跨语言宿主。

同样，不能为了多厂商覆盖引入另一个高层Agent框架来接管现有工具调度、历史或权限。若只复用其传输器，应比较实际可删代码和需要新增的胶水，而不是把支持厂商数量当作直接收益。

## 客户端选型结论

固定版本与逐项源码依据见[独立Rust客户端审计](2026-11-09-rust-client-assessment.md)。检查了当前genai 0.6.5、当日最新genai 0.7.3，以及async-openai 0.43.0；报告列出发布包对应commit、许可证、工具链声明和HTTP依赖。版本结论只对应本次核对，不是未来自动升级策略。

| 选择 | 判断 | 原因与处置 |
| --- | --- | --- |
| 继续当前reqwest与协议层 | **本批推荐** | 已有载体较薄，厂商适配无论如何都要做；当前最少变更可以直接解决DeepSeek/MiMo/Go目标 |
| async-openai `BYOT<Value>`局部复用 | **可行备选** | 能完整保留所需JSON，再交现有Session校验；可用公开ReqwestService关闭SDK默认重试并注入宿主HTTP。不是技术不支持，而是当前可删除代码较少 |
| async-openai默认强类型流 | 不作为统一入口 | 已有不少所需类型，但未知字段及厂商扩展不能据此保证无损；若采用，BYOT更接近当前事实边界 |
| 升级genai并恢复普通高层调用 | 本批不推荐 | 标准化流合并summary/content、跳过未知事件、EOF可生成End；历史编码不能保存完整原生item，需要另一条事实通道 |
| genai 0.7.3 raw_frame_sink | 可访问原JSON，当前不选 | 无返回值旁路回调需要错误与状态桥接，仍受其请求/流生命周期约束；仅替代HTTP/SSE时净复杂度高于BYOT |
| 跨语言官方SDK宿主 | 当前不选 | 引入部署与IPC责任，尚无独有能力收益支撑 |

async-openai的备选不是空泛建议：使用显式冻结Config、宿主reqwest、无重试service、泛型JSON请求/事件，事件继续经过Session.push/finish及CBA错误映射。可替换的是POST/JSON发送和SSE分帧；无法因此删除厂商请求规则、history_projection、ResponsesReplyState、Agent和权限。共享SseDecoder只有全部消费者迁移后才能删除，单独为DeepSeek换库的即时收益有限。

该库还会使用后台任务和无界事件通道，和当前按消费读取的背压不同；接受前需以慢observer与取消夹具证明边界。这是可测的迁移成本，不是推断库不可用。genai的raw sink同样不是不可用，只是需要比本批目标更多的桥接。

因此建议：**不将换库绑在这批服务扩展上；也不增加新的HTTP/SSE实现。继续复用现有公共协议栈，按实际服务补差异。** 不为形式统一删除genai现存DTO依赖，清理或迁移独立评估；如果后续真正需要减少共享SSE维护，再以async-openai BYOT作为首选候选做有限本地夹具验证。

## 厂商选择与真实差异

完整端点、产品、模型、字段和官方来源见[厂商兼容矩阵](2026-11-09-provider-compatibility-matrix.md)。以下是通过相应适配后的新建默认建议，不是当前可用能力，更不是把所有该品牌模型自动改成同一协议。

| 服务 | 建议新建默认 | 需要处理的实质差异 |
| --- | --- | --- |
| OpenAI API | Responses，受模型能力约束 | 保留现有原生密文/summary与SIWC身份边界；旧Chat继续可用 |
| DeepSeek | 已列支持模型用Responses | developer实际当user；明文reasoning content，无summary/密文；移除不支持可选字段，无状态完整历史 |
| MiMo API / Token Plan | 已列v2.6模型用Responses | content明文思考；schema未列summary；非none effort等价开启；两个独立产品和凭据 |
| OpenCode Go | Responses | 全部Go文本模型可由网关翻译访问；生成/目录URL不同，必须稳定session Header和本客户端UA；翻译保真待实测 |
| 百炼 / Qwen | 明确模型和产品完成预算验证后用Responses | 官方列约80%输入限制并自动截断，未找到关闭开关；需按有效输入上限压缩留余量；地区/workspace/套餐分开 |
| Z.AI / GLM | 当前已核实范围先Chat | thinking/clear_thinking、产品不同默认；部分模型不能关闭；完整原序思考回传；工具流文档冲突须按模型核实 |
| Kimi | 明确支持模型可用Responses | developer作system；输出summary、密文恒null；effort与缓存扩展受限；国际API/国内/Code套餐分开 |
| MiniMax | 当前已核实范围先Chat | 某些模型强制思考；完整reasoning_content与工具历史；预算含思考；API和订阅Key不能互换 |

没有找到Responses文档不是证明服务永远不支持；对GLM/MiniMax的结论限定本轮已核实范围。MiMo输出schema未列summary也不等于已经实测所有响应必然省略。实现以精确文档和夹具支持合法形态，真实端点另验。

对于没有可靠动态目录契约的新增服务，不能凭惯例拼`/models`，也不能声称SDK自带静态清单等于账号权限。选定该产品后，应核对其正式目录或沿用工程已有明确模型配置入口，不为这次评估发明一套发现平台。

## 方案场景审查

- 正常路径：新建DeepSeek配置按已核实模型确定Responses；薄适配产生合法角色和参数；收到完整reasoning及工具批次，保存原事实；工具结果配对，下一轮和重启后继续。采用SDK也必须通过这条链，不能只测一问一答。
- 失败路径：流在completed前断开，保留可显示的暂态但不接纳成功、不执行部分工具；错误按已有策略交宿主，不自动切Chat。新增客户端不得在下层又多次重发，放大reviewer已有重试。
- 边界路径：同一Thread切换MiMo与OpenAI，不能因为都叫Responses就转发异源密文；合法缺省summary不得伪造为返回事实。原始content/summary各自保留，目标请求按兼容scope投影。
- Go辅助请求：主方正常、reviewer却遗漏Header仍是接入缺陷；稳定身份应由冻结运行上下文传递，明确子方属于哪个conversation。不能把cache_root_thread_id碰巧存在当作所有请求都具备身份的证明。
- 百炼临界预算：未超过标称总窗口也可能触发服务截断。必须按实际有效输入限额及余量处理，不以HTTP成功宣称完整上下文已送达；具体阈值仍须模型切片验证。

当前方案没有要求改变Agent事实或权限边界。新库普通结果对象若有损，选择原JSON入口或保留当前载体；厂商合法字段形态若与当前校验不符，修改该精确边界。两者都不以“沿用旧代码”为由跳过问题。

## 实施工作量与检验方式

以下从低到高按责任跨度排序，不是日历承诺。新厂商产品、区域及模型尚未选定时，不提供虚假的精确工时。

| 切片 | 相对量/难度 | 主要变更与可验证结果 |
| --- | --- | --- |
| 协议默认与旧配置保护 | 小至中/低至中 | 显式服务枚举和新建默认；旧Chat配置往返保持原值；Custom继续两格式；不触发自动重发 |
| 已有DeepSeek Responses | 中/中 | 清除不支持参数、角色映射、明文reasoning和完整工具/终态；现有目录、认证与UI可复用 |
| MiMo API与Token Plan Responses | 中/中 | 协议共享、服务身份分离；reasoning结构/开关、缺省summary、模型限制；两产品分别记录证据 |
| Go | 中/中至高 | 服务入口、两套URL布局、目录和模型资料；稳定会话Header、UA及所有请求方上下文；完整恢复链路 |
| 单家新增Chat服务 | 中/中 | 百炼/GLM/Kimi/MiniMax逐家处理产品身份、目录、thinking及工具历史；不是复制URL表就算完成 |
| 更换整套客户端 | 中至大/中至高 | 同时触及网络、错误、流、类型和旧路径回归；不能计入“新增一厂商的小适配” |
| 原生Messages/Gemini | 大/高 | 新协议编码、思考/签名历史和事件适配；单独批次，不作为Go前置 |

实现阶段优先复用本地HTTP/SSE夹具，先证明正常多工具及下一轮回传，再证明缺失终态、HTTP错误、取消、历史恢复和跨来源切换。Go另外证明目录/生成地址分开、UA与Header覆盖主方/子方/压缩/reviewer。接线后按实际影响面运行测试；不用每新增一家就穷举所有平台和模型。

真实服务是否严格遵循文档、账号套餐权限、网关翻译是否完整保留思考与用量，都不能仅靠源码调查证明。实现后以用户指定服务和模型做有界体验；不把短问答成功当成工具和恢复验收。本次评估没有读取凭据，也没有产生付费模型调用。

## 推荐推进与尚未承诺的内容

当前实施顺序以[渐进计划](../practice/model-provider-expansion-plan.md)为准：用户要求先归档脏基线，协议选择和最少差异随DeepSeek完整闭环交付，再MiMo、Go及新增厂商。客户端评估已经完成，不再设无限延长的调查前置；不先做没有消费者的通用能力框架。Go是明确必做项，新厂商候选不应挤占其位置。

评估已能作出的决定是：Chat仍需保留；官方预设可隐藏协议选择；DeepSeek/MiMo可做Responses；Go可先只用Responses；本批无需迁移客户端或增加跨语言SDK宿主。实施尚未开始。

未决事项限定到对应切片：新增厂商的具体产品/地区、最终模型范围、无文档目录、百炼有效输入阈值及GLM工具流文档冲突；真实端点的完整流/恢复证据。它们不妨碍先完成DeepSeek接线，也不能被本次报告冒充已验证。旧profile是否升级继续按用户明确选择处理，不批量迁移。
