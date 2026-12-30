# 公开网页检索

## 使用

用 `web_search` 找来源，`web_open(url)` 取得正文窗口与 `doc_ref`。用 `web_find` 定位，再以 `web_open(doc_ref, offset)` 续读。沿 `next_offset` 可读完长单行。匿名服务的限额与模型服务独立，失败时不会自动更换服务或申请凭据。

## 行为规则

### 工具与来源

- 应用Session提供web_search、web_open、web_find；纯库须显式注入检索服务。应用使用匿名Parallel MCP，服务独立于生成模型，不读取或转发模型凭据。只发送必要公开query/URL，不附加仓库正文或会话全文。
- web_search返回可得的标题、URL、片段和时间，缺字段不编造。片段只是线索，关键判断读取原文；回答引用来源URL，内部doc_ref不展示为用户来源。
- web_open必须且只能提供url/doc_ref之一。URL每次明确获取并创建新的不可变正文；ref只读原快照，不刷新、不联网、不从历史摘录重建。URL必须HTTP(S)、无用户名密码，工具不接受文件路径。
- 当前适配器为URL读取传递完整页面提取目标并请求full_content，避免把服务的缺objective/search_queries建议转嫁给没有这些参数的web_open。服务真正返回的warnings仍保留，不按提示文字过滤。
- web_find对取得文本做字面非重叠匹配，最多50项且受输出预算限制；未命中只表示取得正文内没有，不证明整个网站没有。网页是外部资料，不成为宿主指令或授权来源。

### 阅读与完整性

- offset从0开始按Unicode scalar字符计数，原样保留换行、正文和代码；CRLF计两个字符，不冒充原站源码行号。
- 默认窗口最多6000字符，最终序列化Output最多32KiB；因字节上限缩窗时，next_offset按实际返回字符推进。长单行/多字节正文能够续读。
- source_completeness与窗口分开。服务未声明全文完整性则unknown，HTTP200不表示完整；local_document_complete仅表示本地未再次裁剪取得文本。保留warnings和acquired_at，不承诺每次现场抓取。
- 检查逐URL errors，不因MCP成功信封把失败当正文；缺full_content或只有excerpts不安装全文缓存。标题、片段、警告等元数据有界，过长来源URL不裁成另一个URL。源文本不完整时本地续读不能补齐。

### 内存、引用与生命周期

- 完整页面缓存仅在实际Session内存，不另落盘、不写用户仓库、不扩大仓库工具访问范围。返回模型的有界摘录、来源和引用仍按普通Output持久保存。
- 默认每篇UTF-8正文2MiB、总驻留正文16MiB、最多64篇。单篇超限不静默留前缀。采用LRU，先预选足够可淘汰项再修改，失败不部分驱逐。
- 活动读取通过强引用固定正文，不淘汰且计入预算；无法腾出空间则可恢复容量错误。短锁不跨网络或全文扫描。正文预算不冒充整个进程内存上限；响应解析/在途工作另有字节、期限及Worker并发上限。
- 每实例/页引用不复用，淘汰不保留无限URL墓碑。失效时提示使用先前结果URL重开，不自动重抓或补造旧页。
- 同Session跨Turn、Steer、压缩保留；Session重建、切走后重新打开、程序重启释放。当前模型切换若重建Session也失效。子方独立空缓存，继承的父ref不能访问父缓存；按URL自行读取。恢复不重放网络请求。

### 权限、执行与失败

- 参数格式、边界与 URL/ref 互斥先校验；无效请求直接返回参数错误，不申请审批或联网。有效的 search 及 URL open 按网页工具自身规则进入统一审批：Ask 由用户决定、Auto 由独立审核器决定、Full Access 不要求普通网页读取审批。未获准时不得借宿主 MCP client 发请求；批准不授予命令联网能力；网页动作不申请文件写权。Shell 的 `permissions.network` 不参与网页准入；ref 读取/find 不联网，只访问当前资源引用；若附带不适用的扩权参数则直接拒绝，不弹审批。
- 沿现有Shared Worker、执行域容量及Call/Output顺序，不走Coordination绕Exclusive；惰性连接，每次调用拥有客户端运行体，不在启动/子方创建时自动联网或创建永久后台服务。
- 原始HTTP/SSE每响应8MiB，在JSON/事件解析前累计流式字节，不只看Content-Length。连接15秒，操作115秒加最多5秒关闭；实际资源退出后才释放Worker容量。
- 未接纳的取消迟到结果不安装、不淘汰旧页、不发布第二Output。参数、deny、过期、网络/服务/提取、容量和超时错误形成普通可恢复Output；不复制远端私有诊断，不增加自动重试/换服务/命令抓取回退。
- 缓存为易失运行状态，不建页面持久事务；Output失败仍沿原Session fail-stop，之后不使用缓存。完整页不额外写入日志。关闭时取消/回收在途工作并释放缓存，无磁盘TTL清理或管理UI。

### 不支持范围

不新增登录私有内容、Cookie/验证码/浏览器操作、PDF等非网页文本、完整动态站点、域名治理/强制代理或通用MCP平台。服务附带支持不扩大承诺；离线测试与真实服务效果分别验证。

## 责任与验证入口

src/web/cache.rs拥有引用/LRU/窗口/find；src/web/parallel.rs消费官方rmcp并规范化来源/错误，限制原始响应；src/tools/web.rs负责参数、取消接纳及 Output；联网调用的审批由工具编排层完成。SessionFactory在普通/父子/恢复装配独立缓存，不改变仓库读取范围。

- `cargo test --lib web::cache`：Unicode/长单行、find、LRU、pinned预算、失败不部分驱逐、实例隔离。
- `cargo test --lib web::parallel::tests`：真实shape、逐URL错误、拒绝excerpts冒充全文、JSON/SSE解析前流式上限及取消回收。
- `cargo test --lib tools::web::tests`：非法 URL 不请求、取消迟到、字符续读及 32 KiB 上限。
- `cargo test --test web_retrieval`：Agent跨Turn、持久摘录/重建失效、服务失败恢复、命令禁网下的网页审批与 Call/Output 因果。
- `model_runtime::tests::web_tools_are_injected_for_parent_child_and_reopened_sessions`：应用装配。
- `parallel_public_search_long_page_and_missing_url`是显式ignored真实服务测试，不属于默认离线回归。
- `parallel_full_page_fetch_has_no_missing_objective_advisory`显式验证全文提取目标、页面尾部和缺参建议；不扩大web_open模型参数面。

[早期真实样本](../docs/archive/2026-11-05-web-retrieval-p0.md)只覆盖当时的服务表现。后续验证见[当前状态](../docs/STATUS.md)，服务质量、额度、完整性与扩展候选见[延期事项](../docs/DEFERRED.md#协作skills文件引用与桌面体验候选)。
