# Codex 本机网页资源加载对照

调查日期：2026-12-11。由受派 subagent 只读调查，主 Agent 汇总。未修改或运行参考应用，未对 FloQuant 网页做 Codex 实机资源加载测试；这里是方案输入，不是 Clew 实施授权。用户反馈与截图见[目录入口](README.md)。

## 有证据支持的区别

- [官方 Browser 文档](https://learn.chatgpt.com/docs/browser#preview-a-page)明确描述开发服务、本地 route 和手动 file-backed 页面预览。手动展示与 Agent 操作不是同一权限路径。
- 本机 Codex 安装版本 `26.1209.2433.0` 的 `app/resources/app.asar` 被只读解析。其中 `.vite/build/early-bootstrap-916-e757f8dcf84b8754.js` 的 `euT()` 区分 `file_html`、`local_http`、`remote_http`（字符偏移约 2079200）；`ebK()` 将原始目标 URL 交给 `webContents.loadURL(o)`（约 2491500）；该导航路径未转换成 HTML+资产快照。`ehC()` 设置 sandbox/contextIsolation/webSecurity 为 true、nodeIntegration 为 false（约 2102254）。这些是固定安装包的静态定位，压缩符号与偏移不可用于其他版本。
- 本机 bundled browser 插件 `26.1209.21633/scripts/browser-service.mjs` 中 `nM()` 仅允许 `http:`、`https:`、`about:blank`。这是 Agent Browser Use 的 URL 准入，不能据此推断手动 file-backed 页面不能展示。
- 本机 Codex 开源参考仓库版本为 `013972416711fafcc05fee618d42d22d1a4e3c7c`，本轮未从该仓取得 Desktop 本机资源加载器的直接实现证据。

以上安装包与插件为机器上的外部只读参考，不随本仓交付，不是构建依赖；未复制其代码。

## 对当前问题的意义

Codex 已核对的导航路径采用真实 URL 和浏览器加载器，而 Clew 当前采用静态收集 HTML/CSS 引用后的内存快照。标准浏览器子资源请求可覆盖 JS 后续设置 `img.src` 的情形，静态扫描不能自然覆盖。[Electron webContents 文档](https://www.electronjs.org/docs/latest/api/web-contents#contentsloadurlurl-options)提供 `loadURL` 的接口依据。

因此，只放宽 `../` 路径仍不能完整修复当前静态资源收集模型。值得进一步评估的是：保留正常相对 URL 解析，让资源按请求加载，再由宿主沿已有读取权限逐个准入。

不据此直接采用无限制 `file://` 读取。[Electron 安全文档](https://www.electronjs.org/docs/latest/tutorial/security#18-avoid-usage-of-the-file-protocol-and-prefer-usage-of-custom-protocols)建议优先受控自定义协议；Clew 的 Rust 权限所有者和[桌面规则](../../../capabilities/desktop-local.md#行为规则)也不因主文件展示而扩大读取范围。

## 未证明与待决定

- 尚未证明 Codex 对 `../资源` 的确切目录授权算法，或是否有其他原生层资源拦截；不能断言其允许任意父目录文件。
- 没有 FloQuant 在 Codex 内的逐资源实机证据，不能宣称本次已验证该网页在 Codex 全部正常。
- Clew 若转为按请求读取，仍需确定资源根从何而来、Rust 如何沿用原任务权限并处理请求生命周期；不在本轮自行扩大范围、启动服务或修改实现。
