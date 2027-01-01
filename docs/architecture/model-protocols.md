# Model protocol architecture

本文说明模型适配、流接受、历史状态与目标请求投影；行为约束见[模型协议规则](../../capabilities/model-protocols.md#行为规则)。配置与运行实例装配见[接入架构](model-access.md)，整体责任见[架构总览](ARCHITECTURE.md)。

## Response stream and domain acceptance

`crates/responses-protocol`拥有唯一Responses流状态及两种固定模式：`ResponsesOff`保留完整终态权威、可省略增量item ID及核心身份一致性检查；`Native`保留严格原生身份、核心身份与工具事实一致性（reasoning密文以output_item.done为准，非身份展示字段不作全对象深等）及空终态按真实连续done项收尾。公开面为`Session`、`Mode`、`Error`和完整响应校验函数`validate_complete_response`。模式在创建Session时固定，无独立开关组合、回调注册或应用依赖。两种模式共用项记录、已闭合参数的严格JSON语义比较、终态正文权威和EOF处理；库区分自然完成与已观察的非自然终态，并允许宿主读取终态usage；明确 response.incomplete 的上下文窗口原因交给既有一次压缩恢复。未知非工具扩展不进入执行事实，未知非空消息 phase 作为未标注展示元数据处理。库返回响应JSON，不派生领域回答/工具批次，不拥有网络、认证、重试、History或执行。Pi转换基线只保留在独立移植实验，生产无兼容特性、请求转换器、JS JSON、快照、参数修复或费用计算。

生产模型在`ProductionModel`枚举处按接入方式分流。SIWC的`src/model/siwc.rs`拥有请求策略、HTTP与错误分类，`siwc/stream.rs`选择Native模式并把原始回复交给`responses_state`准入；普通Custom Responses的`model/responses.rs`按思考策略选择ResponsesOff或Native模式，与API共用请求、原生History及密文来源规则。OpenAI固定接入按冻结策略选择ResponsesOff或Native模式；Native复用responses_state及History原生状态准入；固定接入的HTTP请求和错误分类由sdk_stream拥有。固定服务身份保留至请求编码；DeepSeek Responses按真实模型支持校验，使用明文reasoning、system宿主投影及根生成端点，不套OpenAI可选字段。新建推荐协议与旧显式协议合法性分别判断。SDK和SIWC各自保持原错误分类；SSE字节分帧仍由`chat_wire`共享，负责字节边界而不解释协议。

`responses_state`与`history::ResponsesReplyState`继续拥有原生字段、namespace/phase、调用批次、最终回答和持久回放作用域准入。这不是第二套流状态：协议库证明流事实一致，领域层证明这些事实可作为本地History和工具意图；领域校验也服务于离线恢复，不能因网络已校验就移除。SIWC请求仍由应用从合法History组装，普通API的服务默认/开启使用Native并按API认证摘要、端点及模型隔离回放作用域；应用Custom Responses同样按Off、ServiceDefault或Enabled策略选择流模式，不使用Chat思考方言。

## Production adapters

`model::production`用直接枚举`ProductionModel`实现统一Model契约，分发到自定义`ConfiguredModel`或专项`SdkModel`；接入类型与协议分开，不按模型名猜厂商。`SdkProvider`限定OpenAI、DeepSeek、MiMo、OpenCode Go、Kimi、GLM与MiniMax，既有SDK配置名称保持兼容，推理HTTP由工程的sdk_stream承接。普通采样入口统一原始SSE请求（Gemini 保留既有明确CONTINUATION协议），完整返回入口委托空正文观察者；不再调用genai客户端。共享chat转换仍使用genai消息/工具类型，固定请求映射复用其ModelName、ReasoningEffort与Usage类型；依赖版本不变。冻结认证不读厂商环境回退，Chat选择SdkStrict准入，Custom维持原兼容策略，不增加另一Harness。

OpenAI固定接入复用Responses Session与project_response，对原始SSE的完整成功终态及全部output校验，不使用genai规范化视图。工具前助手文字附在同一批次的AssistantState，沿原提交/持久化/恢复路径回传。模型目录投影按profile协议分别检查Chat/Responses证据，旧cache新增字段缺失时保持未知。

`ConfiguredModel`与SDK使用共享`model::history_projection`读取历史，按显式协议选择私有`model::chat_wire`或`model::responses`编码；普通Responses发送不再经过Chat中间消息。Chat、Responses、Anthropic Messages 和 Gemini GenerateContent 均以各自合法明确终态为执行准入，区别不完整生成与结构错误，保持工具批次在成功终态后原子接纳；已报告用量独立于接纳落账。Chat 明确finish_reason后的干净EOF不需要额外[DONE]，其他协议不照搬该收尾规则。未知非工具扩展在各自适配器安全过滤，不修改宿主工具授权。SDK与自定义适配器都只拥有传输、协议转换和错误分类，不拥有执行、重试或历史真相，不引入远端会话状态。应用主模型、压缩与独立验证统一用ProductionModel；通用诊断示例仍直接使用ConfiguredModel。旧DeepSeek包装与CLI不恢复，专项以新接入类型存在。认证、容量和协议规则见模型服务契约。

## Standard provider extensions

P4继续沿显式provider枚举组合协议适配：Kimi复用Responses Native，GLM/MiniMax扩充明确Chat reasoning dialect；共享SSE与领域准入不另建状态机。`SdkProvider::validate_reasoning`拥有模型特定Off/effort规则，配置和UI复用，协议语法及历史投影仍由各自owner负责。

目录membership与模型能力是不同来源：Kimi/MiniMax读取正式目录，GLM官方标准地址提供带OfficialReference的参考成员。`CatalogModel.membership_origin`只解释成员来源，旧缓存可缺省，不取代metadata字段级证据、账号权限或容量owner。model_catalog不猜GLM目录API，选择器复用既有生命周期行展示参考日期/URL。

## Go conversation context

`ModelRequest.conversation_thread_id`承载非秘密所属Thread身份，和`cache_root_thread_id`分开。Agent从现有SessionIdentity生成，自动压缩源请求、ModelCompactor、审批PolicyModel及标题任务显式传递；不增加SessionFactory字段、全局会话映射或持久格式。只有固定Go发送器将该身份变成HTTP Header，纯History投影及协议库不依赖Header。

Go目录由model_catalog按独立gateway路径获取并解析嵌套真实资料；模型原生API列表不等于网关可服务格式，Responses能力参考只补实际text成员、带官方来源，不生成账号权限或模型成员。

## Reasoning state and history projection

`model::reasoning`拥有Chat思考策略、显式方言声明及接收校验，历史准入委托统一请求投影；生产适配器负责捕获明文状态；`history::AssistantState`将状态附着在完整助手消息或工具批次，Agent与Thread store沿原提交路径原子保存、恢复，不另建思考日志。容量计量包含状态，Trace不承载其正文。

SIWC与普通OpenAI API共用原生状态基础，认证及传输分别拥有：`history::ResponsesReplyState`拥有不可变、已校验的有序原生回复及回放作用域，私有保存原生JSON以保留已支持字段，不能通过任意JSON修改绕过校验；`model::responses_state`拥有显式completed回复接受与History回放。Agent在归一化/提交前核对状态与领域响应，Thread store同事件保存并完整验证后恢复；调用快照仅为协议续接表示，Registry与Call/Output仍是执行真相。原Chat表达维持独立。`model::history_projection`拥有无I/O、不可持久化的目标请求表示，集中校验源状态/工具因果、提取全部受支持的文字/思考/工具记录，按目标scope逐段复用原生状态或生成可移植表示；工具编号碰撞只在请求中成对重映射。Chat、Responses-Off、OpenAI Native与SIWC共享该投影，接收侧严格验证保持独立。ModelCompactor校验源事实后交当前目标编码；含原生状态的自动压缩沿既有new_context checkpoint，普通Chat无原生状态保持原语义。

## Fixed OpenAI integration references

OpenAI 固定接入的 HTTP/SSE 由工程适配器承接，genai 0.6 系列只保留共享转换类型；[官方 SDK 列表](https://developers.openai.com/api/docs/libraries)没有官方 Rust SDK。Responses模型参数依据见 [GPT-5.4](https://developers.openai.com/api/docs/models/gpt-5.4)、[GPT-4.1](https://developers.openai.com/api/docs/models/gpt-4.1)，工具协议依据见 [Responses 迁移说明](https://developers.openai.com/api/docs/guides/migrate-to-responses)。这些是既有实现采用的来源，本轮文档迁移未重新核验线上资料。

普通API思考档位与不能关闭的模型约束核对于2026-11-04：[官方部署检查表](https://developers.openai.com/api/docs/guides/deployment-checklist)。主推理、压缩及请求估算采用同一策略编码。
