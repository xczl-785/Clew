# 通用 MCP：会话文本资源证据

现行入口见 [MCP-007](../mcp-client.md#mcp-007-使用已登记服务的文本资源)，授权边界见 [MCP 契约](../../contracts/MCP_CONTRACT.md)。本记录只覆盖文本资源，不把将来图片、资源模板、订阅或任意第三方服务兼容记为通过。

[MCP 2025-11-25 Resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources) 区分能力声明、列表与正文请求。CBA 在现有设置中单独保存用户许可；产品不在检查/握手期间做后两者。会话读取用同一 MCP 连接上的临时引用，不自行访问外部地址。对接资料里的 URI 是服务协议数据，不是本机文件或 URL 权限。

## 实证

用隔离 HOME、配置与进程；仅受控本机 MCP 和模型替身。链路验收以实际模型请求、审批、协议计数和持久结果为准，路由测试不访问真实服务、帐号或密钥。

| 层 | 已核实结果 |
| --- | --- |
| 协议所有者 | `cargo test --offline --locked --lib mcp::` 18 项，新增 5 项。资源独立服务可以启用；检查不请求列表/读正文；实际多页列表与精确原会话、原读取绑定；重列旧编号、其他服务/会话、错 URI 与不支持的正文均被拒。目录限制 8 页、128 项、累计 512 KiB，读取 128 KiB wire / 32 KiB 投影，仍共享一次 8 秒期限。 |
| 实际 app-server 与模型 wire | `cargo test --offline --locked --test mcp_resources_app_server` 2 项。Auto 下分别要求人工批准：拒绝列出/读取均零；批准后同一次连接实际列表两页、读取一次；另一个假 URI 接收端零请求。模型从真实工具返回取得编号，原 Call→Output 四组留存；伪造编号、错服务、直接 URI、关闭再打开后的旧编号不发请求。未启用、未声明能力、网络拒绝时不公布资源工具、不访问资源。 |
| 实际桌面与 CLI 回读 | 隔离 Mac `npm run dev` 7 段、0 未捕获页面错误。原生界面新增仅资源服务，保存默认停用、资源默认关闭、切换授权零访问；503 未知不冒称没声明；一次成功握手和一次关闭，零列表/读取；明确检查声明后才可切启用，撤最后许可前须先停用。CLI 独立进程读回同一事实。680×600 暗色详情无页面横溢；匿名工具、STDIO、OAuth 界面仍通过。 |
| 既有真实数据面 | 匿名 HTTP 真实 app-server 5 项、受管 STDIO 真实 app-server 4 项回归通过，包括超时、无重放、单次人工批准、受管组回收。 |
| 桌面 Host | TypeScript 类型检查与 `node --test desktop/test/mcp-settings.test.mjs` 9 项，验证无效字段、已确认声明方可推广，以及仅资源的 STDIO 服务仍走本机确认。 |
| CLI / TUI / Rust Host | 管理相关 bin 20 项、真实 `desktop_data` 3 项通过。CLI 与桌面共享 CAS，不能撤最后许可或以地址替换带入许可；更换地址默认清许可、停用。检查分别返回已声明、未声明和未知（无批准网络时零连接）；TUI 在三个语言包均区分已存许可与实际公布工具。 |

## 重跑入口

真实 Mac Dev 以 [桌面黑盒](mcp-desktop.md#复跑) 内同一脚本进行，额外置 `CBA_QA_OAUTH_SETTINGS=1 CBA_QA_RESOURCE_SETTINGS=1`。资源设置页验证使用专门资源服务；未经批准不会送出资源列表或读取。CLI 和 TUI 的配置来源不另设。
