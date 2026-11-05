# 公开资料搜索与读取：固定版本实现比较

本文封存2026-11-05的固定版本调研，不作为当前实施授权或选型指令。范围和先前调查见[网络探索](2026-11-05-network-exploration.md)，当前动作只看 [STATUS](../../STATUS.md)，验收见[收口记录](../closed/2026-11-05-web-retrieval.md)。当时使用external-exploration，三个subagent分别调查DeepSeek Harness、本地Codex、OpenCode与成熟组件；优先理解DeepSeek Harness的实际实现，再比较共同结构。

## 结论

可复用的主要部分是搜索/内容服务、HTTP/MCP 客户端和 HTML 转换库。三个工程均把模型工具和检索服务分开；差别集中在长正文的保存、引用和续读上。

现有候选没有被证明可直接给 CBA 提供完整的长文续读/定位闭环。可以沿用成熟服务并做小范围接入，但不能把“接好 search/fetch”当成全部目标完成。当前建议先试一个现成服务，验证能否获取目标正文，再决定受控文本资源的适配范围；没有选定供应商，也没有开始实现。

## 固定版本与证据边界

| 来源 | 固定版本 | 调查方式 |
| --- | --- | --- |
| 本地 DeepSeek Harness | `619162c7f8a7f028e2e23f559ceef11822770f2d` | `D:\Program\deepseek-harness`，工作树干净，无 CodeGraph；本机 remote 是 `xczl-785/deepseek-harness` fork，不代表官方默认分支 |
| 本地 Codex | `013972416711fafcc05fee618d42d22d1a4e3c7c` | `D:\Program\codex`，只读源码与测试定义 |
| OpenCode V2 | `1e4ad07511ac6f1161b1c589aedf00aadade1a98` | 官方 `anomalyco/opencode` 的 2026-11-04 提交，线上及临时只读浅克隆 |
| Exa MCP server | `93c0d5e1fecfc1ec9bf70fa9f3633962a1f2fa8a`，package 3.4.3 | 官方开源实现及第一方服务文档 |

未构建、运行外部项目、安装依赖或调用真实搜索服务；源码里存在测试不等于本轮执行通过。费用、限额、站点提取质量和实际 Rust 接入尚未验证。

## DeepSeek Harness：最直接的分层参考

### 工具与检索分开

链路为 `web_search(query)/web_fetch(url) → WebRuntime → provider`。

`packages/web/web/src/types.ts` 定义普通数据契约：搜索结果有 `content?`、`sources[]`、`truncated`，source 必须有 URL，可选 title/snippet/publishedAt；抓取结果有最终 URL、HTTP status、HTML/text body、truncated。`src/index.ts:140` 对来源数量统一裁剪，`:157` 分发 fetch；没有页面资源表。

模型工具负责参数校验、提示、结果格式化和展示，provider 负责获取内容，主会话使用的模型与搜索服务可以独立选择。无需照搬 Cordis 插件体系或多个 provider 的配置平台。

### 搜索复用现成服务

| provider | 实际接入 | 重要边界 |
| --- | --- | --- |
| Exa | REST `/search`，请求 highlights，取首个非空 highlight 为 snippet | 没有 highlight 的条目丢弃，不返回生成答案 |
| Perplexity | `/chat/completions` | 保留生成答案，来源优先 search_results，缺失时用 citations URL |
| DeepSeek | Anthropic-compatible Messages，声明 `web_search_20250305` | 只接受结构化搜索结果；不把模型散文解析成搜索事实；额外消耗一次辅助模型调用 |

证据：`packages/web/web-search-exa/src/provider.ts:74`、`web-search-perplexity/src/provider.ts:73`、`web-search-deepseek/src/provider.ts:145`。它们使用 Node 原生 fetch，不要求 MCP 或搜索 SDK。带凭据请求拒绝自动重定向。

工具默认最多 8 条来源，只向模型提供 query 参数。没有通用时效/域名过滤或结果分页；部分 maxResults 是事后裁剪，不减少服务调用成本。未见独立的完整搜索响应字节 cap。

### 本地抓取与成熟转换库

`packages/web/web-fetch-http/src/provider.ts` 实现匿名 GET、取消、超时、同 origin 重定向、charset 解码、Content-Type 和有界响应。默认 30 秒、最多 5 次重定向、响应 5,000,000 字节、解码正文 100,000 字符。跨 origin 返回具体错误，让模型显式访问新 URL。非 2xx 保留真实 HTTP status，不伪装成传输失败。

工具层 `packages/web/tool-web/src/fetch.ts` 使用 [Turndown](https://github.com/mixmark-io/turndown) `^7.2.4` 和 `@joplin/turndown-plugin-gfm ^1.0.67` 将 HTML 转成 Markdown。它是格式转换，不等于正文区域识别。WeakMap 只缓存同一结果对象的格式化，不是按 URL 的页面缓存。

**默认产品并没有启用完整抓取。** `packages/bundle/base/cordis.patch.yml:396–418` 挂载 DeepSeek 搜索，但 `fetch: false` 且无 fetch provider，注释原因是本地 fetch 的私网/SSRF 保护延期。抓取存在于可选插件与组合 fixture，不能把有实现说成默认产品可用。

### 长内容不足以照搬

fetch 参数只有 URL，没有 offset/find/ref。截断时提示获取更具体 URL；重复相同长 URL 仍可能只有相同前缀，fragment 也不证明按章节提取。

通用 spill 把最终格式化工具输出保存到文件，返回 head/tail preview、路径及 read/grep 指导；base inline cap 为 50,000 字节。`packages/web/tool-web/tests/spill.spec.ts:82–90` 有真实组合接线；`packages/spill/spill-policy/src/index.ts:107` 生成 locator。

**spill 保存的是格式化结果，不能恢复 provider 更早截掉的内容。** spill 失败为 best effort，保留 inline 输出，也不保证严格输出上限。该方案可以借鉴职责分法，不能直接视为完整页面快照。

仓库及 web packages 为 MIT；tool-web 是 `0.1.0-rc.7`，依赖多个 DSH/Cordis/Schemastery workspace peer，不是可直接用于 Rust 的独立抓取库。为转换器引入整个 Node/Cordis 运行时收益不足。

## Codex：完整接口依赖远端资源服务

补充前轮调查：当前版本不仅有 hosted web_search，还存在 `codex-rs/ext/web-search` 的普通 function tool `web.run`。该独立搜索 feature 仍为 UnderDevelopment、默认关闭，并受 provider capability 限制；不是所有接入都默认提供。

接口包括 search_query、open(URL/ref_id, lineno)、find(ref_id, pattern)、click(ref_id, id)。客户端解析参数，再经 SearchClient 将 commands POST 到 provider-relative `alpha/search`；返回模型可读 output 和 opaque results 元数据。源码不包含搜索引擎、正文抽取、网页缓存和 ref 解析服务。

证据：`codex-rs/codex-api/src/search.rs:31`、`src/endpoint/search.rs:14`、`ext/web-search/src/tool.rs:96`、`src/output.rs:18`、`src/extension.rs:42`。请求还携带搜索 session、当前模型和近期对话上下文；session 不能直接等同持久页面缓存，跨重启引用有效期无法从客户端确认。

它最值得参考的是：同一资源引用、行号续读、页内定位和最终来源 URL 分工清楚，内部 ref 不直接展示给用户。但 endpoint 的服务可用性并不随任意模型支持 function call 而成立；扩展本身还依赖 Codex core/认证/provider，不宜整体搬入 CBA。

## OpenCode：超长结果复用文件读取

[websearch](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/tool/plugin/websearch.ts) 返回 URL、标题、片段；[webfetch](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/tool/plugin/webfetch.ts) 接收 URL，输出可读文本。两者没有共同 document ref。

[通用 tool-output](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/tool-output.ts) 默认超过 2,000 行或 50 KiB 时保存完整工具文本，返回预览与 outputPath，7 天后清理。后续 read(offset, limit) 和 grep 定位文件内容。这里的“完整”指到达公共层的工具文本，不包括 HTTP 5 MiB 上限之外未获取的内容。

这种机制无需专门的网页 open/find 协议，但 CBA 的 read_file/search_text 仅支持绑定仓库内路径，且 read 有 1 MiB 文件上限；不能直接用它们读取宿主结果文件，也不应把网页产物默认写进用户仓库。适配时必须明确结果资源归属及读取入口，保留原始来源 URL。

## 现成服务与 Rust 组件

### 搜索和正文服务

| 候选 | 可复用部分 | 当前核对的限制 |
| --- | --- | --- |
| Parallel MCP | web_search、web_fetch，按 objective/search_queries 提取相关片段或 full_content 全文 | 新 schema 无 offset/find/document ref；session_id 为关联调用，不是页面读取身份 |
| Exa MCP | 搜索与 /contents 抓取，来源元数据，开源 MCP adapter | web_fetch 默认 maxCharacters=3000；无 offset/find，增大上限是重抓，不是同快照续读 |
| 直接 REST | DSH Exa 等实现证明可以薄接入 | 要自己适配服务接口，但不必引入通用 MCP 平台；是否比成熟 SDK 更合适要看最终服务 |

Parallel 官方把旧 Search MCP 标为 legacy。OpenCode 固定版本仍使用旧端点；新接入应核对[统一 MCP 现行说明](https://docs.parallel.ai/integrations/mcp/quickstart)，可只开放 web_search/web_fetch。匿名可用但限额较低，认证调用及额度按当时服务条款。旧端点的 schema/header/限额不能直接套用新入口。

Exa [webFetch 固定源码](https://github.com/exa-labs/exa-mcp-server/blob/93c0d5e1fecfc1ec9bf70fa9f3633962a1f2fa8a/src/tools/webFetch.ts) 明确 maxCharacters 和来源字段；[服务 README](https://github.com/exa-labs/exa-mcp-server/blob/93c0d5e1fecfc1ec9bf70fa9f3633962a1f2fa8a/README.md) 说明 hosted 匿名和认证模式。自行运行该 Node adapter 仍依赖 Exa 后端，不等于自托管搜索引擎。源码许可证 MIT，服务条款另计。

### Rust 候选

| 组件 | 用途与适配价值 | 不能代替的部分 |
| --- | --- | --- |
| [官方 rmcp 3.8.0](https://docs.rs/rmcp/3.8.0/rmcp/) | Tokio 客户端、Streamable HTTP、reqwest transport、list/call tool；与 CBA 的 reqwest 0.13 系列相近 | 来源保存、长文续读、页内定位；不必打开 server/macros 或建设通用管理平台 |
| [htmd 0.5.6](https://docs.rs/crate/htmd/0.5.6) | HTML→Markdown，代码/表格/链接结构，无 Node/browser；Apache-2.0 | 搜索、HTTP、正文区域识别 |
| [dom_smoothie 0.18.2](https://docs.rs/dom_smoothie/0.18.2/dom_smoothie/struct.Readability.html) | Readability 思路的正文/元数据提取，支持 text/Markdown；MIT | HTTP/搜索；启发式对 API 文档是否误删内容仍需样本验证 |

rmcp 3.8.0 [许可证](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.8.0/LICENSE) 处于 MIT→Apache-2.0 迁移，旧未重许可贡献保留 MIT，不能简单记为单一 MIT。上述组件未安装或编译，最终依赖兼容和选取范围仍需验证。htmd 与 dom_smoothie 是不同路线的候选，不是必须同时引入。

## 共同结构与最小验证建议

共同流程可以表达为：搜索来源 URL → 获取正文和来源元数据 → 返回有界片段 → 保留足够正文以供续读/定位 → 最终引用原始来源。前三者均把模型工具和具体获取机制分开；不需要为此先引入网络代理或复杂 provider 框架。

优先验证一个现成搜索+抓取服务，必要时使用官方 rmcp；若选择直接 API，则沿用已有 reqwest。服务无法覆盖的本地 HTML 转换可用成熟 Rust 库，不手写 Markdown 转换器。

需要 CBA 自己明确的薄适配包括：结果与 URL 的身份关系、正文保留位置、受控范围读取/定位、取消与上限、以及上游截断的真实反馈。它不应扩成通用文档平台；这次也未找到可直接替代全部适配的现成资源层，不据此推断不存在。

选型验证使用已确认的四类场景：直接官方 URL、问题搜索后核实、GitHub 公开源码、长官方文档后半段读取。分别记录未找到/HTTP失败/服务限额/正文截断，不能以 HTTP 200 或首屏可读代替完整验收。下一步适合少量真实样本验证候选服务，而不是继续扩大代理或浏览器调研；执行需在后续已确认范围内安排。
