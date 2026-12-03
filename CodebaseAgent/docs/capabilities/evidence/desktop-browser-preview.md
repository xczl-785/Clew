# 右侧工作区｜本机网页预览复验

## 实现入口与取舍

- `desktop/src/renderer/RightWorkspace.tsx` 的「浏览器」是与「更改」「终端」同级的首页卡；＋只打开首页。标签沿用工作区作用域（项目、实际路径、会话或草稿），布局、收起和切换规则不另起一套。
- `desktop/src/main/browser-preview.ts` — `BrowserPreviews` 用 [Electron WebContentsView](https://www.electronjs.org/docs/latest/api/web-contents-view) 直接承载真实网页，不改站点的嵌入策略，也不放宽工作台 CSP/开启 WebView。网页独立于可信工作台。主进程持有页面、导航状态和生命周期；工作台只请求类型化操作、报告可见范围，遇上层 UI 隐藏原生子视图。原生子视图不是 CSS 层，因此不能用 z-index 修复遮挡。
- `previewAddress` / `allowedPreviewRequest` 校验解析后的主机和协议，重定向与请求也过边界。允许本机开发服务的 HTTP(S)/WebSocket，不导入任何认证或远程服务，不等同于通用网络沙箱。

## 复跑

在 `CodebaseAgent/desktop` 运行 `npm run build`（开发态另需已准备好的 `npm run sidecar`）。以独立绝对路径设置 `CBA_QA_TMPDIR`，执行：

```text
node test/e2e/desktop-browser-preview-check.mjs
```

实际包可先 `npm run package:dir`，将包内可执行文件的绝对路径放到 `CBA_BROWSER_PACKAGED_EXECUTABLE`。可选 `CBA_BROWSER_TEST_TLS=1` 额外用 OpenSSL 生成一次性自签证书检查拒绝，不安装或改变系统信任；`CBA_BROWSER_OUTPUT` 可将外壳和原生网页分别截图。两张截图独立捕获，不能替代主进程原生 bounds 与当前视口的自动比对。

## 实测

- macOS ARM64 实际 Electron 与同版本 Rust 打包目录（另跑开发态）：从按钮打开并载入真实本机 HTTP 页面，通过原生网页输入、点击、读取响应；前进、后退、锚点和点击触发的 History API 处理、真实刷新和重定向后地址正确。
- 真实请求拒绝外部导航/重定向和外部资源；弹出窗口、下载、网页全屏、权限、浏览器认证和自签名 HTTPS 拒绝；模拟本机服务暂时关闭后，同一标签刷新恢复。无 CBA/Node bridge，无额外原生窗口和外部浏览器。
- 原生边界按实际工作区子区域验证，含调宽、应用内全屏、设置/会话查找弹窗、窄覆盖层、Escape 和收起重开。在同一标签保留表单值、滚动与 cookie，原 WebSocket 在收起时仍接收合成开发更新；两标签存储隔离，切会话/关联 worktree 不串，返回恢复原页；关闭和退出不留附着网页。合成模型只收到原有对话输入，未收到网页数据。
- 桌面宿主 35 项、工作树只读 5 项、原工作区 6 组、终端 5 组、归档 4 组通过。Windows 标题栏形状另做 Chromium DOM 回归。未实测原生 Windows/Linux、用户实际缩放或由系统信任的本机 HTTPS 服务；不将 Mac 或 DOM 受控布局当作这些实机结果。
