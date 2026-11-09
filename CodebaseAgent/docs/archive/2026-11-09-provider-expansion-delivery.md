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
