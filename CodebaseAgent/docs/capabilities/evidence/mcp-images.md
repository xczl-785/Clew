> 更新：图片 gate 已改为[共享能力解析](../../practice/image-capability-resolution.md)，以下为原 MCP 管道交付证据；原三型号边界不再是现行完整支持范围。

# 通用 MCP：类型化 PNG 结果证据

现行行为见 [MCP-008](../mcp-client.md#mcp-008-将-mcp-图片作为原工具结果送给已知模型)。与 [W4b 文本资源](mcp-resources.md) 为同一用户许可、会话及原 Call；没有另起图片读取入口。

## 依据与范围

- [MCP 工具内容](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) 与 [资源内容](https://modelcontextprotocol.io/specification/2025-11-25/server/resources) 将字节和 MIME 与常规文本分开。服务自报类型不足以证明数据，执行后还须实际验证。
- [Responses 函数结果](https://developers.openai.com/api/docs/guides/function-calling#formatting-results) 支持类型化数组；官方公开规格逐个确认 [GPT-6.2 Astra](https://developers.openai.com/api/docs/models/gpt-6.2-astra)、[GPT-6.2 Sol](https://developers.openai.com/api/docs/models/gpt-6.2-sol)、[GPT-5.4](https://developers.openai.com/api/docs/models/gpt-5.4) 支持图像输入和 Responses。客户端按实际固定提供者、公共 API 地址和精确 wire model 一起判断，协议名本身不是能力证明；不猜测其他模型。
- 接收为精确静态 `image/png`，上传/渲染外部链接与实际图片理解不属于本轮。测试使用生成像素、假配置、受控本地服务，没有实际供应商密钥。

## 边界与观测

- 只解析 MCP `ImageContent` 或同一获准资源的匹配 `BlobResourceContents`。一次工具最多尝试两张 PNG，单资源最多一张；输入压缩 PNG 88 KiB、长宽各 1024、重编码 PNG 128 KiB。整轮最多四张 / 384 KiB，现有 MCP wire 上限、等待期限、审批与连接撤销不扩大。
- 在持久普通结果成功写入后，图片在这一轮临时按内部 CallId 保存。合法图片用同一调用的 `function_call_output.output` 中的 `input_image` 传递，与 `input_text` 同组；不新造用户消息。容量不足会省图，不因图改变原纯文字会话的压缩/继续路径。图像的估算预留上限不是供应商实际用量，真实 usage 仍按 API 回报记账。
- 便携结果说明图片字节没进入该段文字。类型化图片及明确重复的字节不进 CBA 持久文本、普通事件或诊断；不把模型对内容的正常文字解释当作图片附件。完成、失败、取消、压缩、恢复不会自动重新下载图片。
- 图片请求不跟随重定向；普通文字传输路径不改变。HTML/链接、音视频、未知格式、持久附件和 GUI 显图不属于本轮。

## 验收层与复跑

在受控隔离的配置与临时目录下运行：`cargo test --offline --locked --lib mcp`、`cargo test --offline --locked --test mcp_images_app_server`。实际桌面回归复用 [Dev 黑盒](mcp-resources.md#重跑入口)。

| 层 | 证据 |
| --- | --- |
| 合并 Rust 专项 | `cargo test --offline --locked --lib mcp` 共 43 项通过；其中 PNG 解码 7 项、原协议中图片提取/身份 4 项、Agent 当前轮与持久化 5 项、固定模型协议 3 项。验证压缩/容量不足可省图、结束与重开无图片、未完成/无法写入不传图，以及真实 usage 不用估算替代。 |
| 真实生产 SDK 序列化 + 回环 | 使用固定官方配置门控后，只在测试中接到本机模型替身；推理配置两态均在对应 CallId 的原函数结果传送类型化 PNG，兼容重名历史调用映射；307 不触达第二接收端。这里验证产品载体和协议，不证明对真实 OpenAI 账号成功上传或模型理解图像。 |
| 真 native app-server 二进制 | 3 项通过：Custom Chat、未知 Custom Responses、借用已支持名称 `gpt-5.4` 的 Custom Responses 均只给同一 CallId 的文字和图片省略说明。真实审批拒绝、旧批准、伪造调用不发服务请求；关闭重开不重放。会话事件、日志及历史均未发现夹具原始图片。 |
| 真实 Mac 桌面入口 | 隔离 `npm run dev` 7 段通过；原生设置/检查、OAuth 未授权、仅资源服务及真实 Ask 回归仍有效。未把 PNG 给 renderer 展示或复制；开发安装捎带的 PNG 授权文档逐字节一致。TypeScript、MCP 主进程 9 项、桌面 shell 23 项均通过。 |
| 原数据面回归 | 实际 app-server 的匿名 HTTP 5 项、受管 STDIO 4 项、文本资源 2 项均通过；逐次批准、旧引用、真实无重放及组回收未退化。 |
