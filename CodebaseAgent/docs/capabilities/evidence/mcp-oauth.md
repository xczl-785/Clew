# 通用 MCP：公共 HTTPS 服务显式 OAuth

当前入口和行为见 [MCP-006](../mcp-client.md#mcp-006-http-oauth-显式授权)，边界见 [MCP 契约](../../contracts/MCP_CONTRACT.md)。本记录不把协议夹具、授权设置与真实第三方登录混为一谈。

## 参考与取舍

- [MCP 2025-11-25 授权规范](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization) 定义资源元数据、PKCE 与令牌的资源绑定。支持预注册公共客户端或授权服务明确公布的公共动态注册，暂不支持 CIMD、客户端秘密、私网 OAuth 或非 macOS 凭据。
- [Codex MCP](https://learn.chatgpt.com/docs/extend/mcp) 的显式授权入口可作为产品参照。CBA 不因普通检查或工具调用打开浏览器，桌面登录另须当前页面发起及主进程本机确认。
- Ariadne `2491c306` 的契约和验收用于交叉核对凭据存放、取消和失败语义，不直接搬它的设置界面、连接所有者或专用集成。

## 已验路径

| 层 | 证据 |
| --- | --- |
| 授权协议与实际受控工具链路 | `cargo test --offline --locked --lib oauth` 9 项；本地合成授权/资源服务实际完成发现、注册、S256、回环、取令牌和刷新。拒绝不调用；有效批准恰调用一次，真实请求带对应 Bearer，输出给该次模型调用；会话授权替换或取消后拒绝旧动作，401/403 和断线不自动重放。这里的回环测试服务不代表实际产品允许私网 OAuth。 |
| 生产地址和配置边界 | `cargo test --offline --locked --test mcp_oauth_contract` 2 项；发布态拒绝私网/不受支持的地址/配置秘密，匿名配置保留。 |
| 所有权、保护凭据与并发 | Rust 主程序 OAuth/管理组 18 项；假凭据库、不改真实 Keychain，以实际文件配置和进程锁验证版本失配、不替换健康授权、同授权刷新不改 epoch、刷新结果不明不重用、仅本机注销和切换后旧授权失效。未加索引的状态投影不会接触凭据库。 |
| 主进程与浏览器边界 | `node --test desktop/test/mcp-settings.test.mjs` 7 项，测试替身检验当前文档/任务绑定、主进程原生确认与取消路由。子进程已失败时晚到的确认不能打开浏览器；凭据与授权码不进普通 renderer 状态。 |
| 现有入口无回归 | 实际 macOS app-server `cargo test --offline --locked --test mcp_http_app_server --test mcp_stdio_app_server` 共 5+4 项；匿名 HTTP 数据面、STDIO 进程回收、逐次批准、网络拒绝和不重放。 |
| 原生桌面保存与检查 | 实际 Mac 隔离 `npm run dev` 整组 6 段，0 个未处理界面错误。选 OAuth 后按 Escape 不写；重新选中保存为停用，真实 CLI 读到本机未授权；检查显示「需要 OAuth 授权。」且不连服务、不登录、不开浏览器、不接触系统默认钥匙串。保留 W3 的匿名、并发、STDIO 和审批用例。 |
| 基线 | TypeScript、桌面 shell 23 项、Rust 格式、Git whitespace 均通过。 |

## 未验证范围

未连接真实第三方授权服务或提交真实密钥，未在默认系统钥匙串执行真实 OAuth 写入、授权码兑换或注销。未人工确认系统浏览器、原生钥匙串交互、供应商实际 OAuth 兼容性，也未验证 Windows/Linux 授权。注销只撤销 CBA 的本机授权，从不承诺撤掉服务端会话或浏览器登录。范围亦不含资源、图片、工具以外的任意 MCP 能力或第三方服务安装。

## 复跑入口

桌面从同一 [Dev 黑盒](mcp-desktop.md#复跑) 启动，另加 `CBA_QA_OAUTH_SETTINGS=1`。此开关只读取隔离的假配置并验证设置和检查，不点击真实授权按钮、不访问系统默认钥匙串；其他前置与 W3 相同。
