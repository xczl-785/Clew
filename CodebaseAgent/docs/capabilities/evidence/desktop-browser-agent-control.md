# 浏览器 Agent 控制｜边界与复验

## 谁拥有操作

- `desktop/src/main/browser-preview.ts`：保留原 Native WebContentsView、私有浏览器会话、既有导航策略与网络权限。可信确认绑定当前已载入的 loopback 页面，目标身份来自已有登记项目、实际目录和来源会话的工作区键。Agent 不能自行打开、挑选、导航或授权标签。
- `desktop/src/main/browser-control.ts`：一次性用户授权只消费原会话的下一次手动任务。接纳实际 writer、线程、轮次和调用，使用有限期限、请求去重和单一在途操作。当前可见标签不承担授权身份；浏览器的 DOM 检查与发动作分开，发出前复核活租约和页面代次。Stop 先撤销未来指令；发出过但无确认的动作返回不确定，不重试。页面状态不重载或回滚。
- `desktop/src/main/browser-control-dom.ts`：固定隔离世界程序，只处理该 guest 顶层页面，返回有界可见结构和短元素引用。不会接收自由代码、选择器、URL 或通用网络请求；不读表单现值、密码输入、文件、Cookie、存储、其他页面或框架。指针只在可见原页、已命中的点击或文字动作处绘制，点击穿透，不注入 OS 输入。网站可遮挡或移除这层装饰；可信工具栏才显示真实授权、任务状态和停止控制。
- `src/desktop_display.rs` 保留两条独立的类型化回执。浏览器工具声明只附加到已授权的当前模型请求，不写进固定工具前缀、World State 或 MCP 目录。Stop 同时撤回尚未生成请求的声明；已发给模型的请求不能收回。授权轮的声明字节会变化，可能影响该轮提示缓存，未测缓存命中。普通对话、TUI、子代理及恢复后无授权时没有此声明。
- 跨 origin 的受控顶层请求在 WebContents 和本机浏览器会话的请求入口核验；完整导航撤销控制，但已开始的顶层导航在终止前仍按原 origin 校验，含 HTTP 重定向。普通本机网页资源、后端请求及 WebSocket 并不因此只限该端口。只对用户控制的测试数据授权；点击仍可能改变实际开发服务数据。本站外浏览器、真实账户、自由脚本、桌面鼠标、接管/继续和多标签合并授权均不支持。

## 复验入口

Mac 的隔离测试均使用本机合成模型、临时 Git、两个不含账号的 loopback 页面和真实 Electron，不使用用户历史。构建匹配的 sidecar 后，在 `CodebaseAgent/desktop` 运行：

```sh
npm run sidecar
npm run build
node --test test/browser-control.test.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-control-check.mjs
```

先创建绝对临时目录。可设置 `CBA_RENDERER_OUTPUT` 保存实际 guest 合成的指针截图。工具接入、主进程作用域与网络生效以实际 E2E 为准；测试中的只读截图和受控夹具调整不是产品侧接口。

Mac ARM64 真 Electron 入口已覆盖 10 组：既有会话的授权前、首次授权采样、Stop 后及下一轮的真实 HTTP 工具声明；可见页点击/输入/滚动和实际指针像素（125% guest 缩放、分栏调整）；同一会话双标签和不同会话各自保留页面、草稿及焦点；遮挡／重渲染、同源 SPA、刷新、关闭和窄窗 Stop；直接跨回环端口和同源 302 在取消竞态中均未命中目标服务。另有主进程 Stop 在调度前的确定性测试，以及 Chat Completions／Responses 的临时工具追加与固定前缀、历史保持测试。原生 Windows/DPI、真实模型自动选择工具与服务端缓存命中未实测；未打包发布，也没有改动用户验收工作区。
