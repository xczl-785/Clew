# 官方接入渐进交付（2026-11-09）

行为与阶段范围见[渐进计划](../practice/model-provider-expansion-plan.md)，当前动作只看[STATUS](../STATUS.md)。本记录保存实施及验证证据，不代替稳定契约或用户体验验收。

## P0：文档基线

从`68e8ac4`复核已有差异：3份tracked文档修改、6份本专题新文档、暂存区空，无生产代码或依赖改动。相关路径经检查后独立提交为`f6ed7d9`；未stash/reset或混入兄弟工程，未因文档运行Cargo。

## P1：协议默认与DeepSeek Responses

新建官方DeepSeek的精确`deepseek-flash`/`deepseek-v4-pro`使用Responses/Off；旧显式Chat、未知模型和覆盖地址不自动迁移。新建默认与合法协议分开校验；OpenAI固定入口仍保持既有Responses范围，没有借此扩展OpenAI Chat。

固定服务身份保留到请求编码。DeepSeek官方v1 base仅在Responses装配时规范为root，冻结scope与实际端点一致；自定义路由和Chat保持。关闭发送none、默认不传reasoning、开启只允许low/high/max；不发送不支持的store/cache/include。宿主更新和压缩摘要按原位置编码system，独立规则仍按既有user表示。

领域状态精确允许合法content-only reasoning，原JSON中的summary缺省保持缺省；不新建Mode，不改协议终态权威或未知项拒绝。单个合法新形态的支持同样用于持久恢复校验，不伪造summary来绕过恢复。

TDD已取得三类行为红证据：SDK拒绝DeepSeek Responses、领域状态报missing reasoning summary、目录新建仍选Chat；修改后相应检查转绿。

验证记录：

- `cargo test --lib model:: -- --test-threads=1`：109通过；包括新两轮本地HTTP工具/明文状态保存恢复、实际请求字段和历史中段Host位置，以及既有OpenAI/SIWC/Custom/Chat/压缩链路。
- `cargo test --test responses_state`：15通过；新增原样保存/恢复/回放和非法content/summary形态。
- `cargo test -p responses-protocol`：28项测试及1项compile-fail doctest通过；新增content流矛盾、ID、缺省summary和缺终态。
- `cargo test --bin codebase-agent deepseek`：4通过、1项显式live目录检查忽略；没有运行live。
- `model_metadata::tests`：7通过；目录显式否定优先、精确官方模型与端点隔离。
- AppConfig 19、SDK管理6、选择器31及新增管理行为1：去重57项通过；新管理测试使用FakeCredentials，不依赖真实环境认证。
- 格式与差异检查通过。

一次并行的production组运行有1项日志内容断言失败，输出仅捕获WARN而缺预期DEBUG；该项单独及完整model组串行运行均通过，较早完整model组并行亦通过。未修改无关日志测试，不将其描述为确定的生产协议缺陷；若重复出现应独立定位日志捕获并发问题。

P0/P1轻量复核已完成：发现并收窄了意外放开OpenAI Chat的分支；补齐Off/默认实际请求字段和中段Host顺序反例。当前没有已知阻塞问题。尚未调用真实端点或迁移用户配置；本阶段技术证据不等于真实服务体验，也未单独安装新程序。

## P2：MiMo两产品Responses

P1代码提交为`3086576`。P2沿已建立的公共协议边界扩展v2.6三型号；API/TokenPlan分别记录官方证据。新建官方profile采用Responses/Off，旧Chat、未知ID及覆盖端点不迁移。SDK保持明确服务身份，开启固定high只表达开关，不接受profile effort强度；不发送include/cache。回放scope加入产品身份，同URL同key仍隔离API与TokenPlan原生item。

预期红证据为SDK拒绝Responses、目录新建仍Chat、选择器错误显示强度；实现后绿。新增2项本地wire/原状态测试通过，覆盖Off/Default/Enabled实际字段、两个产品HTTP路径、明文保留及交叉回放隔离。资料层8项通过；配置/管理/UI去重60项通过。完整model组串行112项通过（其中包含并行准备的Go独立上下文单测），格式及差异检查通过。P2有界复核未见阻塞，不迁移用户配置、不调用真实模型，实际体验仍待验证。

Go会话上下文已独立并行准备，尚不随P2提交；P3再集成目录、生成接口及Headers。公开GET Go目录核对发现其容量/模态/能力使用嵌套字段，因此P3需显式读取真实rich字段，不能只用基础id清单或误把原生API列表当成网关全部格式。

## P3：OpenCode Go

P2提交为`ae96020`。新增独立`opencode_go`服务及配置入口，显式API key、Responses-only、空extra_body，新建动态目录profile默认ServiceDefault。gateway base为`https://opencode.ai/inference/go/`；目录追加`v1/models`，生成追加`openai/v1/responses`，均发送CBA自己的UA。

实际公开目录GET不需要密钥，已核对其真实嵌套limit/modalities/capabilities；Go专属解析保留字段来源，支持MIME模态、显式能力否定和没有默认值的effort数组。官方Responses兼容参考只用于实际目录text成员，不以底层native api列表推断网关全部格式；未知、非text或覆盖地址不获得虚假官方保证。

`conversation_thread_id`来自已有持久Thread身份，主采样、两层压缩、reviewer重建及重试、自动标题显式传递；子Thread独立，cache root不变。只有Go发送器把它映射到`x-opencode-session`，没有身份先拒绝、不产生生成请求；目录不伪造对话身份。Go原生scope保留独立服务身份及真实生成URL。

P2/P3轻量复核发现scope.endpoint原先仍为通用`/responses`，已修正为真实`/openai/v1/responses`并加断言；未发现其他阻塞。另修复显式DeepSeek官方root未获参考的问题：root与/v1都识别，原安全URL匹配及其他路径限制不变。

验证：

- 模型组串行114项通过；包括Go缺身份前置拒绝、实际路径/UA/Thread Header、跨模型实例稳定、真实Agent读文件→保存Thread→新Session恢复续聊和压缩；同时回归DeepSeek/MiMo、旧Chat/OpenAI/Custom/SIWC。
- `responses_state`15项通过。
- 独立上下文相关lib测试10项、自动标题6项通过；只增加请求上下文，不增加持久字段。
- Go配置/管理/选择器/Provider表单去重86项通过、1项原导出测试忽略。
- 目录11项、资料9项、诊断6项通过；官方DeepSeek root后续修正再跑资料9项和诊断6项通过。
- 红证据覆盖缺身份时错误进入网络、Go嵌套容量未读取、入口/schema缺失、默认Off及effort覆盖明确否定；对应修改后转绿。

未读取真实凭据、未调用付费或真实生成接口；唯一外部运行核对是公开Go目录GET。服务账号资格、区域、真实多轮及网关翻译保真仍待用户体验。P4候选的具体产品/地区尚未确定，不能以P0–P3交付冒充整批新增厂商或整专题P5关闭。

## P0–P3安装与收口

P0/P1及P2/P3两次集中轻量复核完成；Go生成路径由SdkProvider私有方法统一拥有，HTTP与scope共同使用，防止两个拼接点再次漂移。最后生产组24项串行回归通过；本地化8项、cargo fmt检查和diff检查通过。静态UTF-8及本批文档链接检查通过。

标准`./scripts/dev-install.ps1 -NoPathUpdate`成功构建并安装Windows debug程序。校验对象是脚本实际产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`，与`C:/Users/Admin/.cargo/bin/codebase-agent.exe`指纹一致；最初误拿默认target/debug比较已纠正，不修改安装逻辑。

SHA-256：`BF79A00568DC49208B2E56B04D58FB5C6899177F59D47F0FC01631DD77CA32EE`。

本批完成P0–P3的确定性技术交付和安装，旧用户配置没有迁移；真实服务体验、理解复核及P4具体厂商产品/地区仍保留。未把候选未开工或未覆盖平台写成已完成，也未自动请求真实生成服务。

## P4：已选Kimi、GLM、MiniMax

用户随后选择前三家、明确百炼暂时用不到。采用已说明的标准API范围：Kimi国际、GLM国内、MiniMax国内；不包含Coding Plan、订阅套餐或其他地区。Go在`d2d38a9`已交付安装，用户的Go订阅可直接走其专用入口，三家直连各自使用独立API key。

| 接入 | 本批范围与行为 | 一手来源 |
| --- | --- | --- |
| Kimi | 已列三款K3模型Responses；完整summary/工具ID保存恢复，省略OpenAI include/cache/store，已返回null密文原事实保留、目标输入不回传null字段；不能Off，low/high/max | [Responses及schema](https://platform.kimi.ai/docs/api/responses)、[模型目录](https://platform.kimi.ai/docs/api/list-models) |
| GLM | 国内标准Chat，精确5.3/Flash/FlashX官方参考成员（非账号实测）；clear_thinking=false及完整原序reasoning_content，三款强制思考、low/high/max | [快速开始](https://docs.bigmodel.cn/cn/api/introduction)、[思考](https://docs.bigmodel.cn/cn/guide/capabilities/thinking-mode)、[5.3](https://docs.bigmodel.cn/cn/guide/models/text/glm-5.3)、[Flash/FlashX](https://docs.bigmodel.cn/cn/guide/models/vlm/glm-5.3-flash) |
| MiniMax | 国内标准Chat，正式GET /v1/models；M3.1 Flash强制adaptive并有五档，M3允许关闭但不指定effort；reasoning_split=true、max_completion_tokens、完整思考回传 | [Chat兼容](https://platform.minimax.cn/docs/api-reference/text-openai-api)、[正式目录](https://platform.minimax.cn/docs/api-reference/models/openai/list-models)、[原生参数参考](https://platform.minimax.cn/docs/api-reference/text-chat) |

此前研究只核对MiniMax国际资料、未建立动态目录依据；本轮国内正式目录文档提供新证据，已重新核对，不能据旧调查的“未找到”否定当前实现。GLM仍不猜目录接口：官方地址返回带来源/日期的参考成员，覆盖地址明确本地化错误且不发GET。目录成员来源采用可缺省membership_origin，旧缓存保持None；容量和effort沿官方补缺，不把参考值标为端点实测。

架构继续使用显式provider及协议组合，新增GLM/MiniMax明文dialect，不增加SDK依赖、插件注册或另一个流状态机。配置、SDK及UI共用provider模型策略约束，模型名字面传递，不套旧genai后缀规则。已有思考即使无工具或当前Off也原字段保存；不补造缺失状态，原SSE终态/完整批次校验不放宽。

容量与初始请求预算独立：Kimi/GLM文档1M按1,000,000保守投影并注明来源，实际目录容量优先；MiniMax明确1,000,000。Kimi输出上限1,048,576、GLM131,072、MiniMax524,288，三家初始请求131,072，均沿上下文/输出上限夹紧，不把推荐请求量称为服务上限。

验证证据：

- 模型组串行123项通过（包括新Kimi两轮summary/工具及GLM/MiniMax真实本地SDK wire、明文状态序列化恢复、字面模型名/预算字段）。
- 新SDK相关35项、配置23项、Provider表单26项、模型选择器37项通过；前者与后续组重叠，不累加成总数；既有live/导出测试各1项忽略。
- 目录14、资料10、诊断6项通过，包含GLM无HTTP参考、来源/旧缓存兼容、覆盖拒绝及Kimi实际否定优先。
- 容量/初始预算11项、本地化8项通过。
- 各切片先取得目标行为红证据，再实现并转绿；集中局部复核未发现未解决的阻塞。MiniMax目录疑问已由上述新增官方来源排除。

本批没有读取真实密钥或调用生成接口。账号权限、地区、满窗口质量和真实工具多轮仍由用户体验，技术通过不冒充真实模型验收。百炼已移入按需候选，本轮不实施。

P4最终格式及差异检查通过，Windows标准`dev-install.ps1 -NoPathUpdate`构建安装成功。实际`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与安装程序SHA-256相同：`6834E3219A3DEC82B738918DBCF29FB1F246D7C5388958B4F6E75C59D138F76D`。本次只读公开官方资料，没有真实模型调用；源码及文档本地提交，推送安排不自动扩大。
