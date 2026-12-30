# Public Web Retrieval

应用提供web_search、web_open、web_find。稳定行为见[网页契约](../docs/contracts/WEB_RETRIEVAL_CONTRACT.md)，当前交付/待验收只看[STATUS](../docs/STATUS.md)。

## 使用

Agent 可以发起搜索或 URL 读取，不用为此开启 Shell 的联网设置。Ask／Auto 下的有效联网操作仍分别交用户／独立审核器批准，未获准不发送请求；Full Access 下普通网页读取不弹审批。按引用续读和查找不联网。应用惰性连接匿名Parallel MCP，不把模型API key用于搜索；匿名限额和服务可用性独立于模型服务，失败明确返回，不自动换服务/申请凭据。

web_search得到来源URL，web_open(url)获得正文窗口及doc_ref，web_find定位后用web_open(doc_ref,offset)续读。跟随next_offset可读完长单行。offset按Unicode字符计，最终引用原URL。

取得正文只在Session内存，满额淘汰最久未使用页面。模型切换若重建Session，或重开/重启后旧ref失效，按URL重新获取；历史摘录仍保存。子方不能读取父缓存。

## 责任与验证入口

src/web/cache.rs拥有引用/LRU/窗口/find；src/web/parallel.rs消费官方rmcp并规范化来源/错误，限制原始响应；src/tools/web.rs负责参数、取消接纳及 Output；联网调用的审批由工具编排层完成。SessionFactory在普通/父子/恢复装配独立缓存，不改变仓库读取范围。

- `cargo test --lib web::cache`：Unicode/长单行、find、LRU、pinned预算、失败不部分驱逐、实例隔离。
- `cargo test --lib web::parallel::tests`：真实shape、逐URL错误、拒绝excerpts冒充全文、JSON/SSE解析前流式上限及取消回收。
- `cargo test --lib tools::web::tests`：非法 URL 不请求、取消迟到、字符续读及 32 KiB 上限。
- `cargo test --test web_retrieval`：Agent跨Turn、持久摘录/重建失效、服务失败恢复、命令禁网下的网页审批与 Call/Output 因果。
- `model_runtime::tests::web_tools_are_injected_for_parent_child_and_reopened_sessions`：应用装配。
- `parallel_public_search_long_page_and_missing_url`是显式ignored真实服务测试，不属于默认离线回归。
- `parallel_full_page_fetch_has_no_missing_objective_advisory`显式验证全文提取目标、页面尾部和缺参建议；不扩大web_open模型参数面。

入口存在不表示所有平台已验证。P0真实样本见[验证记录](../docs/archive/2026-11-05-web-retrieval-p0.md)，后续证据由STATUS路由。服务没有全文完整性声明，生产保留unknown；不因样本通过改成complete。未实现本地直接抓取、登录、通用MCP或持久页面缓存。

公开资料研究范围已验收；未来[服务质量/额度/完整性增强](../docs/DEFERRED.md#协作skills文件引用与桌面体验候选)、[跨环境与异常专项验证](../docs/DEFERRED.md#协作skills文件引用与桌面体验候选)和[能力扩展](../docs/DEFERRED.md#协作skills文件引用与桌面体验候选)分别由Deferred维护。登记不把这些候选变为既有能力或本次收口欠账。
