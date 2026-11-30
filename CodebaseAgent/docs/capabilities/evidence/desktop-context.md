# 本地桌面：已测上下文容量

## 显示的是什么

CBA 原有上下文预检会产生 `ContextTokensMeasured`。桌面在输入栏显示绑定当前 Rust 会话的**最近一次输入估算**，并在详情列出估算用量、有效输入容量、估算剩余、适用的自动压缩阈值和估算来源。有效输入容量扣除预留输出，不是模型的标称最大窗口；混合估算结合上一请求可靠的输入值与本次差量，不能当作精确计费。实际超出容量时保留真实估算及超出量，不显示负剩余。

只有同一线程、Rust 会话与当前轮已经实测且可验证才显示；当前轮开始、压缩、失去连接或切到尚未测量的会话不会投射旧数字。压缩中只显示真实状态，压缩后等新的预检事件再画容量。没有发送过、未连接或很早的历史没有持久化容量记录，就不画零或虚假仪表。Esc 关闭详情返回触发器。`/usage` 仍是已记录请求的累计与最近一次，不是容量、余额或费用。

参考 Ariadne `921008a` 的 `ConversationContextGauge` 位置和轻量显示；其容量图也是独立估计，不用累计用量。CBA 不复制账号接入或编造模型容量，不新增压缩或编辑上下文的控制。

## 最小接口

`events` 原可靠事件 `context_tokens_measured` 可附下列对象，原有顺序及 thread/session/turn/step 不变，旧客户端可忽略新增字段。所传是对应 TraceEvent 的白名单值，不序列化原始提示词、配置、历史、凭据或路径。不改变 Agent 或 CLI/TUI 的估算、压缩、持久或授权规则。

```json
{"context":{"tokens":2048,"input_capacity_tokens":8192,"auto_compact_limit_tokens":7000,"source":"estimated"}}
```

`source` 是 `estimated` / `hybrid`；超出 JS 精确整数时不伪造近似精度或填零。详细错误和静态边界由 `node --test src/renderer/session.test.mjs` 与 `cargo test --bin codebase-agent context_projection_tests` 验证。

## 真实后端测试

`cargo test --test app_server_stdio context_projection_follows_real_preflight_compaction_and_usage_stays_separate` 启真实 Rust app-server stdio 和本地合成模型。第二轮触发真实自动压缩：压缩前混合估算超过 40,000；开始、完成事件不带数值；压缩后同一轮的新本地估算更低。确认可靠身份/顺序，观察对象只含上述四字段。独立 `/usage` 共三次已记请求，输入累计 86,073、最近 73，不计压缩请求也不被拿来算窗口。未使用账号或真实模型。

## 前端复验

在 `desktop/` 运行 `npm run typecheck && npm run build`、`node --test src/renderer/session.test.mjs` 及 `CHROME_BIN=<本机 Chrome 路径> node src/renderer/context-meter-check.mjs`。浏览器覆盖窄宽与深浅、键盘返回焦点、切换与断开、真实绑定字段模拟、压缩前后清理、超限和无阈值；不把它作安装态或真实账号验收。
