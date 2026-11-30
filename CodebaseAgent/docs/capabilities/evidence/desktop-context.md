# 本地桌面：已测上下文容量

## 显示的是什么

CBA 原有上下文预检会产生 `ContextTokensMeasured`。桌面在输入栏显示绑定当前 Rust 会话的**最近一次输入估算**，并在详情列出估算用量、有效输入容量、估算剩余、适用的自动压缩阈值和估算来源。有效输入容量扣除预留输出，不是模型的标称最大窗口；混合估算结合上一请求可靠的输入值与本次差量，不能当作精确计费。实际超出容量时保留真实估算及超出量，不显示负剩余。

只有同一线程、Rust 会话与当前轮已经实测且可验证才显示；当前轮开始、压缩、失去连接或切到尚未测量的会话不会投射旧数字。压缩中只显示真实状态，压缩后等新的预检事件再画容量。没有发送过、未连接或很早的历史没有持久化容量记录，就不画零或虚假仪表。[后续输入栏对齐](desktop-composer-settings.md)用右侧 Ariadne 圆环，悬停和焦点显示短提示，点击无浮层；阈值及精确输入量按真实值保留无障碍说明。`/usage` 仍是已记录请求的累计与最近一次，不是容量、余额或费用。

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


## 独立 Mac 目录包

产品 `6a5ccf1132b5de993a8b2366bb4ec05b9a1346cd`，macOS arm64 本地签名验证。asar `75d45ac12a83dd7424d9fe9af71f5845a135fac21867a71f837c9b89855c51d5`，Rust `cc2617bf8c7ac761e4968eac70259903ef6c74563bf778a8ba078636651645dd`。独立工程、实际 Electron 与 Rust、loopback 合成模型；不使用日常账号或文件。六组原生操作均通过：

1. [第一次估算](desktop-context-images/02-first-real-estimated-context.png)为 7,296 / 64,512，剩余 57,216，阈值 40,000；打开说明没发送请求，Escape 返回小环。
2. [压缩前](desktop-context-images/03-before-real-automatic-compaction.png)看到混合估算 42,033，压缩前最后可靠采样 44,000。真实追加触发自动压缩，[进行中](desktop-context-images/04a-compacting-status-without-stale-measurement.png)只有状态、无旧值或伪 0；新的同轮预检后显示 [7,315 / 64,512](desktop-context-images/04-after-real-automatic-compaction.png)。
3. [/usage](desktop-context-images/05-usage-independent-from-context.png) 的累计输入 86,073、最近 73 与占用独立。查看没有发模型请求，不覆盖当前估算。
4. 空会话不出现假的 0；切回原来仍连接的线程，能看它自己的估算；冷启同历史时不复活旧估算，历史累计仍在。
5. [680×530 深色窄窗](desktop-context-images/06-narrow-dark-real-sample-with-model-and-thinking.png)实际显示有读数的环，仍与模型、思考和发送并存，不裁缺。
6. 冷启后打开原 ID 在未发送前不显示已过期读数，实际第五次本机请求才重新测量。它继续原 JSONL 并恢复真实压缩摘要，不新建重复 ID。

在 `desktop/` 运行 `node test/e2e/desktop-context-check.mjs --fixtures "$PWD/test/e2e" --packaged <Mac App 可执行文件> --artifacts <独立截图目录>`；先设置已存在且隔离的绝对 `CBA_QA_TMPDIR`。不外推 Windows，也不用合成样本评价线上模型的估算质量。 同一组合包还通过独立真窗查找/用量/审批 5、原输入栏 7、以及严格单滚区密度复验。独立视觉审看首发、压缩、恢复及累计用量四张图，无阻塞；这一视觉判断限所看窗口。
