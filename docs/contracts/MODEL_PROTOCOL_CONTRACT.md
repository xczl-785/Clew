# 模型协议与历史投影契约

本文拥有生产请求编码、流式完整响应接受、思考策略与跨协议历史投影；服务配置、身份与目录资料见[模型服务管理契约](MODEL_SERVICE_CONTRACT.md)，事实提交与恢复见[持久恢复契约](PERSISTENCE_CONTRACT.md)，用户呈现见[界面契约](INTERFACE_CONTRACT.md)。发送侧兼容不放宽接收侧原子接受。

## 模型失败原因

模型适配器已识别空响应、流缺少完成事件、工具调用格式错误、响应解析失败或会话历史转换失败时，TUI 提示与桌面失败回执应区分相应原因。服务在流中报告的限流和额度耗尽也应分别提示。原因未知时如实说明，不推测具体故障。对外仅投影固定分类及对应文案，不透传原始响应、凭据或工具参数。

## 独立规则上下文投影

`ModelRequest.instructions` 只承载固定基础编码指令。宿主能力与权限说明继续由 [World State](WORLD_STATE_CONTRACT.md) 按原角色投影。全局与项目规则的版本及位置可随 World State 记录，正文只由当前请求临时携带。自定义 Chat、固定厂商 SDK Chat、自定义及固定厂商 Responses、ChatGPT 登录（SIWC）与 Gemini GenerateContent 都在同一合法规则变更位置编码独立的 `user` 项，不把规则追加到基础 `system` 指令、提升为 `developer`，或伪造成用户提交。DeepSeek Responses 的宿主项仍为 `system`，规则项仍为 `user`。投影不跨未收口的 Call/Output 批次，不改动已有工具、原生状态或真实消息的顺序。只有版本元数据或没有获准正文时，不补造规则项。

旧规则正文能否续用由 Agent 判断。生产模型的连接作用域是由接入类型、协议、实际配置端点、精确模型名及现有凭据或账号连接身份构成的版本化摘要。作用域不匹配或冷恢复时无法证明同目标，不复用旧正文；当前仍获准的规则可在新基线按目标投影。这不是权限授予或缓存亲和标记，也不保证供应商缓存命中。

各发送路线的本地估算使用同一目标投影，规范字节门禁也计入实际挂入规则位置的正文。摘要只使用当前获准规则，具体重置、来源及预算见[项目规则契约](PROJECT_INSTRUCTIONS_CONTRACT.md)。自定义 `Model` / `Compactor` 可用 `ModelRequest::project_rule_guidance()` 只读获取 `(请求 History 下标, 正文)`；下标不是服务请求数组的位置，不能以此写入规则或重建授权。规则临时载体的调试输出只记录字节数，协议日志不记录正文；不将临时正文作为 History、Thread 或 Trace 的规则事实持久化。

协议入口在执行前检查原始 UTF-8、JSON 重复键和整批调用身份。身份歧义、非法命名空间或参数解析歧义阻断整个批次。名称未知或未通过工具 schema 的单项保留独立失败回执。模型名保留真实后缀（含 -max），仅既有显式 SDK 别名映射可拆除档位后缀。

## OpenAI API 接入范围

- OpenAI API SDK使用`https://api.openai.com/v1/`及Responses协议，认证沿现有环境来源或本机凭据引用，不增加ChatGPT登录。模型策略支持关闭、服务默认与开启（可选有效effort），`extra_body`仍为空；服务默认不发送effort，关闭发送none，已核对无思考的精确`gpt-4.1`/`gpt-4.1-2025-04-14`不发送思考参数。`store=false`，不使用远端会话或`previous_response_id`；历史保存、恢复和循环仍由本地Harness拥有。
- 服务默认或开启时请求`reasoning.encrypted_content`，复用公共Native流校验及原生History准入；思考、过程消息与工具事实完整保存，按认证摘要、端点和精确模型作用域回放。密钥变化不复用旧密文，认证本身不写入状态。关闭继续使用ResponsesOff准入；未知/不透明项不得静默丢弃。主推理、恢复与压缩采用同一冻结策略及目标投影，输出预算仍为`max_output_tokens`，缓存key与用量口径不变。
- HTTP400仅有界读取错误JSON；只将已知reasoning参数及拒绝代码映射为固定、可操作的三语错误，保留HTTP状态及既有不重试语义，不展示或记录服务端message和未知字段值。

## Gemini 原生 GenerateContent

- 使用无状态 GenerateContent REST/SSE，不使用供应商云端对话指针。固定基础指令进入 `systemInstruction`，宿主事实与独立规则按原历史位置投影；工具契约使用原生 function declaration。图像角色按下文分开校验；思考政策在回合准备时按有效能力确定为 `generationConfig.thinkingConfig`；适配器验证并序列化，不重查参考或修改数值。`ServiceDefault` 省略该字段；离散档位用 `thinkingLevel` + `includeThoughts: true`，没有通用的 Level Off；预算型用在已声明范围和输出上限内得到的 `thinkingBudget`，明确支持关闭才发送 `thinkingBudget: 0`。
- 仅接受已闭合的成功样本。截断、拦截、未知终态或未知原生内容不返回成功或部分 Call；本地取消不重试本采样。仅 CONTINUATION 携带新令牌且本段有生成进展时，才在原请求上显式续接。所有段共用同一采样期限、最多 16 次请求和 16 MiB 聚合内容预算。只在最终 STOP 后一次提交，跨段工具归属必须明确。各段分别取最后累积用量，合计实际消耗，首次输入量单独用于上下文校准。缓存读不重复计入输入，缺报不补零。
- `thoughtSignature` 留在原有序模型 Part；原生状态同已接受批次或最终正文一并持久化。工具结果按来源 Part／CBA Call 身份匹配，以原调用顺序发回，只在供应商确实给出 ID 时回传该 ID。签名不会写入展示或日志。模型、接入、路由和凭据来源等价时才复用；否则由可移植可见正文和真实工具事实继续，不补造签名、参数或历史调用。

## Anthropic 原生 Messages

官方 Anthropic 和显式 Custom Messages 使用同一个原生适配器。请求目标为该接入的 Messages API（已选基址追加 messages），发送 anthropic-version 和该接入的 x-api-key；Custom 无认证则省略后者。不重定向或降级协议。使用顶层 tools，不创建 Chat MCP 派发入口，不支持 Responses 增量声明或 Anthropic 服务端工具。Anthropic 和 Gemini 仅在切换后仍保留已接纳的 call_mcp_tool 入口时投影对应的宿主目录消息。

只有收到合法终态 message_stop 后才交付本次完整、按 ID 配对的工具调用。思考、签名和私有状态不作为正文；仅同路由且历史前缀未变时原样回放，压缩、编辑或跨路由时退到有标记的公开历史。合法回执图片在原 tool_result 内，不伪装为用户附件；来源、模型能力、大小及格式受既有边界。用量按累计更新，已报输入含缓存读和写；显式缓存断点不代表服务端一定命中。

## DeepSeek Responses接入

- 固定DeepSeek接入的已核实`deepseek-flash`、`deepseek-v4-pro`支持Responses；旧显式Chat继续运行，不在加载或目录刷新时迁移。新建官方端点的已知模型优先Responses，未知模型和覆盖端点不套用官方默认保证。
- 官方`https://api.deepseek.com/v1/`在Responses装配时规范为已文档化的根`https://api.deepseek.com/`，回放scope使用实际规范端点；旧Chat及其他显式路由保持原值。请求保留完整本地input，不依赖服务端会话，不发送不支持的store/include/prompt_cache_key。
- 关闭发送`reasoning.effort=none`，服务默认不发送reasoning，开启可选择low/high/max；不使用Chat reasoning dialect。宿主更新和已接受压缩摘要按原历史位置编码system，避免该服务将developer视为user；独立规则上下文继续遵循上文user投影。
- 开启或服务默认复用Native流和领域准入，保存真实明文reasoning content及完整工具事实；合法缺省summary保持缺省，禁止补造。关闭沿ResponsesOff；不完整/矛盾终态不能返回部分工具批次。认证、端点及精确模型scope继续隔离历史原生回放，异源密文不回传。

## MiMo Responses接入

- API与Token Plan各自的精确`mimo-v2.6-flash`、`mimo-v2.6-pro`、`mimo-v2.6-pro-ultraspeed`支持Responses；新建官方profile采用Responses/Off，旧Chat、未知模型及覆盖地址保持原默认，不迁移v2.5模型ID。
- 关闭发送none，服务默认省略reasoning，开启发送固定high以表达同一开启语义；profile不接受effort梯度，UI只有关闭/默认/开启。不发送include或prompt_cache_key，保留store=false及完整本地历史。
- 明文content-only状态沿公共Native准入原样保存。API与Token Plan认证、端点和回放身份独立，即使显式代理地址与key相同也不跨产品复用原生item；可移植文字及工具事实仍按既有投影规则保留。

## Kimi、GLM和MiniMax标准API

- Kimi国际标准API只对`kimi-k3.1-pro`、`kimi-k3.1-pro-highspeed`、`kimi-k3`启用Responses。默认不发reasoning，开启可选low/high/max；这些模型不提供关闭策略。保留真实summary及工具call_id，原始null encrypted_content保存在History，目标输入不回传该null字段；不请求OpenAI include/cache/store可选参数。完整成功终态、原生scope隔离和工具原子接受继续复用公共实现。
- GLM标准Chat使用`thinking.clear_thinking=false`，保持完整、原序reasoning_content；显式开启为enabled，effort low/high/max。已核实5.3/Flash/FlashX强制思考，SDK配置和UI共同调用provider语义校验，不提供无效Off。
- MiniMax标准Chat显式开启使用adaptive，并发送reasoning_split=true；M3.1 Flash强制思考、支持low/medium/high/xhigh/max，M3允许关闭但不指定effort。请求预算采用max_completion_tokens，包含思考；模型名不经旧genai后缀规则改写。
- GLM/MiniMax已存在明文思考无论当前Off或是否提供工具，均按原字段保留在下一请求中，不转为可见正文、不补造缺省空状态；策略约束生成行为，不删除既有事实。旧DeepSeek/MiMo的兼容空字段和可移植投影保持原语义。SSE终态、类型、ID、批次一致性不放宽。

## 提示缓存亲和

Go会话身份与以下OpenAI缓存亲和独立：每个生成请求发送`x-opencode-session`为所属持久Thread ID；主方、该Thread压缩、reviewer及标题沿用该值，子Thread使用自身值，恢复后不变。请求上下文不写入模型正文、不新增持久格式；Agent从既有identity取值，重建请求方显式传递。Go缺少该身份时在网络前明确拒绝，生成与目录均使用CBA自己的UA；目录不制造对话身份。

Go复用公共Responses终态、完整原生状态和工具批次准入，回放scope区分Go服务身份；不因网关路由或翻译承诺底层模型全部原生能力。Go不发送prompt_cache_key，以自己的稳定session Header提供亲和；既有OpenAI及Custom缓存字段不变。

所有OpenAI Responses请求路径（Custom Responses、OpenAI API SDK与SIWC）在请求体发送`prompt_cache_key`，值为根对话ThreadId：主对话使用自身ThreadId，子Agent使用所属顶层根ThreadId，嵌套子Agent继承同一根值而非直接父级。Custom Responses默认与OpenAI Responses相同，服务拒绝该字段时按普通请求错误呈现，不提供关闭配置。Chat路径（Custom Chat、SDK Chat）及DeepSeek/MiMo/Kimi Responses不发送该字段。本条OpenAI缓存亲和不新增`session-id`/`thread-id`HTTP请求头，也不改变Thread、Session或持久格式；Go会话Header遵循上文独立规则。压缩请求属于同一对话并继承根ThreadId；一次性的会话标题请求保持不携带该亲和。

## 用量计量与缓存写

模型用量中的缓存读与缓存写分别建模：`cached_input_tokens`表示供应方报告的缓存命中，`cache_write_input_tokens`表示写入缓存部分的prompt token。两者均为可选：缺失表示供应方未报告，`Some(0)`表示明确报告为零，二者不得合并。Responses与SIWC读取完成响应`usage.input_tokens_details.cached_tokens`/`cache_write_tokens`；原始Chat读取`usage.prompt_tokens_details.cached_tokens`/`cache_write_tokens`。Chat 同时识别供应商报告的 cache_creation_tokens，原始零值保留。输入、输出不齐时不得虚构完整花费，可信输入仍可校准上下文。字段缺失、`null`或类型不符均按未报告处理，不改变请求接受、重试或History语义。

计量展示使用统一口径：`uncachedInput = provider input - cacheRead - cacheWrite`（下限0），`billedInput = uncachedInput + cacheRead + cacheWrite`，缓存命中率`= cacheRead / billedInput`。会话行只聚合普通已接受样本，主线程与子Agent用量分别统计；压缩事件本身不计入，压缩摘要作为后续上下文由后续普通样本计量；缺失cacheWrite按0参与计费输入但不伪造缓存写事实，缺失cacheRead仍显示未报告。已接受且提供用量的普通样本作为Thread计量元数据持久化，不进入模型可见History；恢复同一Thread会恢复累计和最近样本，规则见[持久恢复契约](PERSISTENCE_CONTRACT.md#请求用量持久化)。缓存计数恢复与服务端缓存保留是两件事；ThreadId使prompt_cache_key继续稳定，不保证服务端仍保留可复用缓存。

## Chat思考控制与能力来源

面向用户的过程回复与内部思考状态分开：Chat 随工具返回的正文作为过程回复，无工具的普通正文仍作为最终回答；Responses 的明确 `commentary` 与 `final_answer` 分别投影，最终回答不拼接 commentary。只有 commentary 而没有工具或有效最终回答时返回无效响应，不新增自动采样循环。完整响应的过程正文随助手状态保存；思考正文、summary 和密文不转成过程回复。系统指令鼓励简短事实说明，解析支持不保证每个模型每轮都产出。

- profile的`reasoning`策略可选关闭、服务默认、开启；省略保持关闭，不能因发现服务默认开启而自动改变现有用户设置。DeepSeek开启可选择实际支持的low/high/max或不指定档位；MiMo API/Token Plan仅启停，不制造分档。策略属于模型，不用共享服务关闭参数代替它。
- Chat SDK采用厂商兼容方言；自定义Chat须明确声明兼容方言及允许的effort列表，支持DeepSeek、MiMo以及GLM/MiniMax的明文状态表示。映射为thinking.type、可选reasoning_effort及reasoning_content，不开放任意字段模板或token预算，未知服务不猜能力。OpenAI API按上文Responses原生路径运行；Custom Responses支持关闭、服务默认及标准effort开启；服务默认不发送effort，也不保证开启思考。关闭采用ResponsesOff，其他策略复用Native状态准入、回放及密文权威规则。SIWC另按下文原生状态边界运行。
- 明确的模型级策略在请求组装时优先于旧服务thinking/reasoning关闭项；服务默认省略生成强度字段，含义不等于关闭；GLM保留式思考及MiniMax分离思考字段遵循上文。保存不切换活跃实例，须空闲时确认应用；主推理、压缩与独立测试使用同一冻结策略，运行中的Step与重试不混用新设置。
- 能力资料按backend、端点、模型、协议与解析认证作用域绑定。DeepSeek明确读取/models中的effort.supported_levels/default_level；不得从SDK枚举反推服务档位。资料注明API来源或官方文档回退，MiMo说明仅开关，自定义注明用户声明或未知。缺失、错误或取消不清空已有有效资料，也不变成“不支持”。
- 同Thread恢复/回切按目标请求投影准入，不因来源协议、明文思考方言或缺少旧思考字段而拒绝整段历史。除上文GLM/MiniMax保留原字段的规则外，声明了Chat思考方言、思考可能启用且本次提供工具时，可读思考映射到reasoning_content；Off、无工具的摘要请求或没有该字段的目标，以明确标注的assistant历史资料保留文字，避免目标忽略字段造成可读信息丢失。开启或服务默认思考时，DeepSeek兼容目标的助手消息及MiMo兼容目标的工具调用消息缺少思考则仅在请求中补空字段；接收侧必需字段校验不放宽，空字段不写回旧记录。实际端点是否接受须专项验证。持久事实、原子接受与容量规则归[持久恢复契约](PERSISTENCE_CONTRACT.md)。
- 思考正文可见性不等于实际启用；本轮不增加复杂思考正文展示，不将正文写入低敏感Trace或协议错误提示。

## Chat协议

以下SSE规则适用于自定义Chat和固定SDK接入。共享聚合器显式区分Custom兼容策略与SdkStrict严格准入；二者都保持完整工具批次与供应商调用身份。

- 发送系统指令、完整本地模型History及ToolSpec，工具结果用原ProviderCallId回传，不发送Agent内部CallId替代供应商身份。
- SSE按完整响应聚合正文或一个有序工具批次，同一帧的多个调用及跨帧参数碎片都不得丢失；批次整体通过身份/JSON及重复ID校验后才交给Agent。
- 缺少成功终态、损坏 JSON、未知调用类型、无效身份及重复 ID 形成协议失败。独立统计尾帧仅补充计量，不追加工具或正文。显式拒答归请求拒绝，不向错误消息复制拒答正文。
- 不把thinking等厂商选项发送给无关服务，不假定普通聊天成功即可支持工具调用。真实联调与确定性wire回归分别提供证据。

## SDK专项响应

- SDK 接入每次尝试统一一次原始SSE请求，完整返回入口委托空正文观察者，Agent、探针与压缩使用相同路径。工程维护固定厂商请求映射、HTTP及错误分类，genai仅保留共享转换类型，不升级依赖或另发请求。Chat每条delta聚合全部工具调用，再经完整批次准入；OpenAI按冻结策略复用公共ResponsesOff或Native Session。正文候选不替代终态权威。
- Chat增量的`role:null`与缺省role均表示未更新，保留此前观察的assistant角色；不伪造默认角色，完整流必须曾给出合法assistant。空串、非字符串和其他非空角色仍拒绝。
- Chat工具调用增量的可选身份、类型及函数字段为 null 时表示本片未更新，不清除已聚合值；参数文本仍按分片追加。该兼容规则不放宽最终准入：调用必须具有完整且稳定的身份和函数名、合法 JSON 参数，SdkStrict 仍要求已观察合法工具类型。稀疏索引按确定的调用归属聚合，不凭位置猜测有歧义的碎片；错误的非 null 类型、身份变化和不完整调用仍拒绝。固定 DeepSeek/MiMo 与 Custom Chat 共用这一聚合规则。
- 只接受一个完整assistant choice及成功终态；通常 stop 对应文本、tool_calls 对应非空完整工具批次。兼容 Chat 明确请求了工具且收到完整 Google 签名批次、assistant 角色和结束标记时也接受 stop。签名只在同一作用域按原消息和调用回传，重启沿用，切换目标不外发。缺失/失败终态、批次不一致、未知类型、重复ID及畸形参数明确失败，不提交部分调用。
- 供应商call_id、usage和完整本地History继续使用统一模型契约；推理、拒绝、签名状态不隐式丢弃。SDK不自行接管Turn重试、取消、工具或持久会话。

## Responses协议

- profile显式选择`responses`，发送完整本地History、instructions和函数工具；function_call_output使用原call_id。请求使用`store=false`，不依赖previous_response_id或服务端会话。
- 仅接受`response.completed`且status为completed、error/incomplete_details均缺省或为null的完整output；终态 output 是权威结果。added 和未闭合增量可修订，已闭合的身份、参数和正文不得冲突。完整终态中的所有工具调用都必须保留。
- EOF、failed、incomplete、重复调用ID、畸形参数或矛盾增量明确失败，不提交部分批次。
- 普通 SDK/Custom Responses 的 2xx 流内 `error`、`response.failed` 以结构化错误对象识别临时限流、硬配额和身份拒绝。格式正确但无法识别的服务错误非解析失败且不自动重试。坏 JSON、非法结构及无成功终态仍不接受；`response.incomplete` 不当作限流。HTTP 429 独立记录状态；若有界 JSON 明确给出硬配额或身份拒绝，不按临时 429 重试。诊断与回执都不传递原始供应商报文。
- ResponsesOff模式支持关闭思考的assistant/output_text和function_call，发送reasoning.effort=none；refusal、reasoning项、签名及加密状态明确拒绝，不能在当前History中无损保存的状态不隐式丢弃。不请求summary/include等可选能力。

协议选择不自动探测或回退；普通API与Custom Responses的Native思考状态遵循上文接入及下文有序状态准入。

## 压缩摘要的来源

普通模型采样区分宿主生成的历史摘要与已提交的真实用户原话。各协议使用自己可兼容的载体，但明确把摘要标成有边界的模型历史参考，而非新的用户消息或权限、暂停、交接、完成决策。不在 Chat 的系统上下文中声称用户显式接受摘要。摘要部分不替代真实用户项，也不触发工具；压缩采样保留原来无工具、同轮继续或独立手动动作的控制边界。

## 用户图片请求

用户图片能力按 profile 的 `image_input`（`auto` / `enabled` / `disabled`，缺省 `auto`）、精确同目标/认证作用域的最后成功持久目录、多厂商 models.dev 参考事实依次推导，再与实际载体已实现的角色编码取交集。显式 enabled/disabled 优先于目录；auto 下目录否定/无效不由参考数据覆盖，仅缺字段才回退。桌面和独立 Rust 模型库只共享一份随包参考快照（与思考档共用）；旧缓存缺图片字段时回到同一随包快照，独立库未获得应用层证据时仍只使用精确 OpenAI 默认。中转站和自定义服务不因非官方 URL 被禁用；未知模型可由显式覆写或有效目录声明支持。Responses 用户项编码 `input_image`，Chat Completions 编码 `image_url`，Gemini GenerateContent 编码 `inlineData`；ChatGPT 登录（SIWC）通过相同 Responses 用户图片编码，仅对随包精确 OpenAI agent 型号有 PNG 和 JPEG 能力证据时开放，不从账号显示名或自定义覆写推断；显式禁用仍可关闭用户图片，不影响工具回图。用户图片能力不授予工具回图，包括同一个模型。GUI、轮前预检、轮内工具目录、实际编码和估算共享准备时的冻结事实，角色独立校验。图片以无像素正文估算加像素预算计量，不将 Base64 长度计为文字 token。能力和 token 预留不等于已成功上传、真实用量或计费。请求体大小、上下文估算与桌面帧上限独立；带图无重定向，不能悄悄降为只发文字。不混用 MCP 工具图能力与角色。

冷草稿只读取同服务、端点、凭据和目录协议的已接受快照，不为此访问模型端点。通用兼容目录只在顶层 `input_modalities` 缺失时读取 OpenRouter 的 `architecture.input_modalities`；明确否定、空或无效的顶层声明不会被嵌套值覆盖。已连接会话的名称和能力快照不保证下一轮设置不变；空闲提交进入正常的轮前准备，只有本轮实际适配器通过准入才可记录和发送附件。拒绝保留草稿，不删图重发。运行中的追加仍按当轮冻结能力校验。

仅本轮保有当前输入附件的模型投影，初始和追加输入各按原提交身份与历史位置匹配，同一轮后续请求可携带已记录的图片。已发请求和它的重试快照不被改写；后续正常轮、冷恢复、手动/自动摘要不携带旧附件字节，只保留必要文本/不可见标记。把本轮未摘要输入移到有效 checkpoint 尾后继续时，逐条核对原始提交与预算，保留各自的正文和附件。具体支持和证据见桌面用户图片。

## 工具结果图片

- 浏览器截图与 MCP 使用同一份经校验、有界、按 CallId 绑定的短期工具图片事实。截图是否可呈现、来源和权限是否合格仍由原桌面宿主独立裁决；模型可收图片不授予页面、会话或内容访问权限。回执元数据不会携带 Base64，持久恢复不重发旧像素。
- 内置 OpenAI SDK 保持原能力。ChatGPT 登录只在同接入的精确模型有 PNG 能力证据时启用现有 Responses 工具图片编码，与同一接入的用户图片独立准入。Custom Responses 按模型使用独立、默认关闭的显式 `tool_image_input`，不从名称或用户图片能力推断；带工具图片的请求禁止重定向。
- Gemini 原生仅在对应 Google 路线的随包精确记录确认 PNG/工具、且满足 Google 的 Gemini 3+ 多模态工具结果契约时开放。图片进入原调用的 `functionResponse.parts.inlineData`；结果中引用对应图片文件名、复用真实 Call 身份与提供方 ID，不把工具图片伪装成用户 Part。未知模型、不兼容作用域与旧 Gemini 不获像素。
- Chat Completions（SDK 和 Custom）不编码工具图片，原 MCP 委派、文本反馈、用户图片能力不变。本轮保留既有图片格式、大小、总量和请求门禁；各路径的本地预留不等于真实计费 token。

## Responses有序状态基础

显式`accept_responses_reply`拥有严格原生响应准入，由SIWC生产适配器复用；`replay_responses_history`通过统一目标投影组装请求。普通Chat、自定义Responses与OpenAI API SDK的接收能力仍按上述范围运行，但可读取已有Responses记录并发送可移植表示；不得将发送侧兼容误当作放宽原生响应接受。

- 仅接受completed回复及受支持的reasoning、assistant message和function_call项；保留顺序、item ID、phase、密文和允许的namespace，未知字段/类型及坏参数明确拒绝。S0a仅接受缺省/null/`functions`工具namespace，其他名称空间不能落到本地同名工具；扩展映射需独立实现。
- 调用批次与回复状态整体校验；嵌套状态不能遮蔽内层原生状态。没有工具调用时，带 phase 的 commentary 与 partial_answer 不成为最终回答；有效final_answer或无phase普通最终消息才可交付，null phase等同未标注但原值保留，空最终正文拒绝。output_text可保留空logprobs数组，非空概率数据仍拒绝，不隐式丢字段。
- 原生回放仅在连接、端点和精确模型scope相同，且原生item/call编号无跨历史冲突时复用完整原件。其他段保留全部受支持message（含commentary）、summary/content和真实工具事实，密文和原生item身份留在原件而不送给异源。Chat文字reasoning作为标注资料，不能冒充Responses原生状态。普通工具批次可编码成function_call/function_call_output，无须伪造原生item。
- 领域CallId及实际Output各自唯一并成对，ProviderCallId仅批内唯一。跨批编号碰撞时生成确定性wire ID并同步映射调用和结果；受冲突影响的原生段降为可移植表示，不改变其他无冲突原生段，不改持久编号。
- 请求投影不得跨过未收口调用追加用户/助手消息，不得接受重复/未知Output、重复领域Call或未完成调用链；不制造工具执行结果。目标投影不修改原始历史，切回或重启仍重新按目标判断原生复用。
- Chat及Responses-Off的本地token启发式基于目标实际请求表示，SIWC继续使用wire字节代理；两者都不冒充精确tokenizer。规范ModelRequest字节硬限保留；目标编码另限制为规范字节数的8倍加64KiB固定余量，防止意外超线性膨胀。
- 规范字节门禁含原状态；token估算不把密文字节解释为实际推理token。SIWC沿用Provider usage锚点及保守的本地估算，线上计量与实际账号资格仍由人工验证。

## SIWC 原生协议

- 流中`error`或`response.failed`携带对象形式的error时，先沿已有服务错误分类处理；未识别的错误保留为独立服务错误事实，不伪装成协议解析失败，不自动重试，也不接受为成功回复。错误对象缺失/结构不合法及未知事件仍按协议失败处理。诊断仅保留error.code/type的有界标识符，不记录message、param或错误对象原文；缺失/非法字段如实标记，不能据此猜测根因。

- 模型固定公开Responses端点，发送`store=false`、`stream=true`及完整本地有序输入；函数工具在`functions`命名空间，由原Agent执行和持久化。保留必要思考密文、item ID与phase，界面不展示思考正文。独立模块收集原生done项，终态与流中间状态必须一致；completed.output为空时，仅能按连续output_index使用真实、全部完成的done项，缺项/未done/矛盾均拒绝，不从delta补造完成结果。Native模式接收`response.metadata`附加元数据，但不将它作为输出项、History内容或完成信号；可选response_id须合法且一致，其他未知事件仍拒绝。非空终态output须与流事实一致；reasoning项的encrypted_content以output_item.done中真实值（含缺失或null）为回放依据，不要求与终态密文逐字节相等，两处密文均须为字符串、null或缺失；该项其他字段仍严格相等。无done项时保留终态原值。该规则适用于普通API与SIWC共用的Native模式，只有成功完成回复可接受。不发送SIWC不支持的输出token上限或采样参数，输出预算只作为本地预留。
