# 右侧浏览器 V3：刷新和可视区截图

## 已做的闭环

现有 `browser_control` 增加 `refresh`、在实际模型支持时增加 `screenshot`。延续手动桌面根任务与来源会话的浏览器路由。先 `observe` 选择已接纳的标签，额外动作不指定地址、不执行脚本，也不把用户的聊天视图切过去。

- **刷新。** 可信宿主须有当前成功普通 HTML GET 的响应事实；重新请求当前合规地址的 GET，而不是用历史状态重载。保留原标签，并让旧元素引用失效。`refresh_ready` 表示新一份可观察文档已加载；`refresh_failed` 表示未取得，不冒充就绪；`started` 表示是否已发。Stop / 超时后已发动作结果未知，不自动重试。遇到 POST、可识别认证/敏感入口或跨边界跳转则拒绝。
- **截图。** 只截原生当前实际展示的 Guest 完整视口，必要时等比缩小；不截桌面、工作台、别的标签或页面下方，也不打开文件。实际不可见时回 `capture_not_presented`；不把截图变成隐式展示，更不为无渲染表面的标签伪造像素。若需要展示，在适当场景可用 V1 `workspace_control.activate`，再观察目标。
- 公开 HTTPS 仍走既有独立 Guest 和合规 GET；本机预览还须原手动任务输入明确给出精确 `http(s)://host:port` origin。主进程不接受模型推断的本机许可。检测到认证/会话流量（包括 Cookie）、明确敏感控制、表单、嵌入或无法检查的表面时拒绝。URL 和 DOM 检查是辅助边界，不证明所有像素皆公开，也不承诺通用网络或敏感像素沙箱。
- 无新权限或提示框。合规 PNG 走既有工具图管道，经 Rust 私有同 CallId 伴随项交给兼容的固定 OpenAI Responses 配置/模型。可视区域上限和工具媒体预算生效；模型不兼容时不发布截图动作，直接调用返回 `model_tool_images_unsupported`。不冒称已送达、已看见；若只收到文字回执，不可据此推断图像内容。图片不写本地持久历史、不进入 UI/普通工具文本、日志或以后轮次。

## 核验

- 真 Mac Electron + 匹配 Rust、隔离项目与受控文本模型：同 ID GET 刷新、重新 observe 第 2 代文档、旧引用失效，后台文件/网页的展示不被一起切换；加载失败仍留标签但不可操作；安全重定向检查和 Stop 后已发刷新结果未知；无工具图能力时不向 Electron 发截图请求。前台演示使用 `CBA_QA_CONTROL_FOREGROUND=1` 的受控窗口信号，不声称真实 OS 焦点实测。
- 独立真 Electron 原生 Guest 验证：白工作台、蓝相邻页、红目标页；实际解码 PNG 是展示的红 Guest 像素。红 Guest 隐藏时拒绝并保留蓝页（诊断实测两个 `stayHidden` 设置都未获得隐藏渲染表面）。浏览器进程真实请求已存在的 POST 文档，不因刷新重放；未命名本机 origin 拒绝；有 Cookie 或密码控件的 Guest 拒绝。截图在途 Stop 时单测证明字节不回调。
- Rust 独立测试可验捕获和投影之间的契约：私有 PNG 进行真实验证重编码，错误或非本次截图不接纳；元数据不携带图片，`Debug` 不印原字节。既有兼容 SDK 测试用隔离端点，真实发送原 Call 的类型化 `input_image` 并消费 Responses SSE；预算、重定向、取消和持久历史过滤保留。原生截图与 SDK 接收路径分别实测，未使用真实付费模型作整链实测。

复验入口：`desktop/test/e2e/browser-v3-check.mjs`、`desktop/test/e2e/browser-v3-native-capture-check.mjs`，隔离 `CBA_QA_TMPDIR`。Windows 原生渲染、真实公开网站（不把本地夹具当公网通过）和真实模型自发选择待验。本版不做浏览器历史前进/后退、持续指针、HTML 执行或终端。
