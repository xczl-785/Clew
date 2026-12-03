# 右侧工作区｜网页预览复验

## 实现入口与取舍

- `desktop/src/renderer/RightWorkspace.tsx` 的「浏览器」与「文件」「终端」并列，＋只打开新标签首页。新标签输入完整网址后回车或选择「打开网页」才导航；常见裸域名只添加显式「打开网页」候选。打字不联网、不查询 Git；[按名称查找本地文件](desktop-workspace-files.md)不使用网页预览。外框、标签、项目/实际路径/会话作用域、收起和切换沿用工作区。
- `desktop/src/main/browser-preview.ts` — `BrowserPreviews` 以 [Electron WebContentsView](https://www.electronjs.org/docs/latest/api/web-contents-view) 承载网页。主进程持有每个网页的内存资料和生命周期；工作台只请求类型化操作、报告可见区域，遇上层 UI 隐藏原生子视图。禁用网页的 Node/特权桥接，不修改既有页面策略以放行访问。显式提交跨区地址会替换当前标签的 guest 和资料；需要保留原页应新开标签。
- `previewAddress` / `allowedPreviewRequest` 按固定 guest 区域检查 URL 和请求。公网预览还查 Chromium 同一会话的 DNS 地址，拒绝非公开地址及本机接口；[Chromium 本地网络访问权限](https://developer.chrome.com/docs/modern-web-guidance/guides/security/local-network-access) 另外禁用，并非代替主框架导航检查。DNS 预检与 Chromium 的实际 socket 建立不原子绑定；不宣称完整防重绑定或通用网络隔离，不限制本机预览服务自己联网。

## 复跑

在 `CodebaseAgent/desktop` 运行 `npm run build`（开发态另需已准备好的 `npm run sidecar`）。设置独立绝对路径 `CBA_QA_TMPDIR` 后：

```text
node test/e2e/desktop-browser-preview-check.mjs
```

- 可先 `npm run package:dir`，将包内可执行文件的绝对路径放到 `CBA_BROWSER_PACKAGED_EXECUTABLE`。可用 `CBA_BROWSER_OUTPUT` 分别捕获外壳和原生网页，不用两张截图代替原生窗口边界比对。
- 默认只访问本机夹具。额外设置 `CBA_BROWSER_TEST_PUBLIC=1` 才访问公共 IANA / RFC Editor / jsDelivr，不登录；用隔离参数把测试 DNS 名解析到一次性本机服务，确认拦截前无到达的连接。公网复验同时检查自签证书，生成证书需要 OpenSSL，不改变系统信任。也可只设置 `CBA_BROWSER_TEST_TLS=1` 跑本机证书检查。

## 实测

- macOS ARM64 的实际 Electron 和同版本 Rust，开发态与实际包：从新标签输入网址回车和候选按钮打开网页，输入过程中没有网页请求或 Git 查询，文件名不能发起浏览；会话顶栏入口独立开审阅，仍可在其中选取文件。载入真实本机 HTTP 页面，原生网页点击、输入、前进后退、锚点、History API、刷新和重定向；本机服务短暂离线后刷新恢复，自签证书拒绝。
- 实际公开 HTTPS 完成 HTTPS→HTTPS 跳转、IANA 自身样式和跨域 CDN 样式加载；公网 HTTP 提示、权限与弹窗/下载限制不变。公开页面的本机链接、“公网形态但解析到本机”的 HTTPS 地址/子资源和 WSS 均被拦截，测试本机端口未收到这些连接；手动两向切换创建新 guest，旧浏览历史、cookie 和本机存储不串。
- 工作区调宽、应用内全屏、设置与查找弹窗、窄覆盖及 Escape、隐藏后原表单、滚动、cookie 与本机 WebSocket 保留；跨会话/关联 worktree 不串，关标签或退出释放。网页不进入 Agent。宿主 URL/请求检查和原工作区、终端回归通过。
- 未实测 Windows/Linux 原生、成功连接任意公网 WSS 服务、系统受信任的本机 HTTPS 或用户自有网站。公网 WSS 仅有路由检查及实际私网 WSS 拦截证据。未覆盖每个网络/操作系统下的 DNS 行为和所有浏览器网络机制。
