# 浏览器 Agent 控制｜边界与复验

## 所有权与信任区

- `desktop/src/main/index.ts`、`browser-preview.ts`：Desktop 普通手动提交为真实 writer/任务登记来源项目、实际目录、来源视图和此时已载入的浏览器标签。可信渲染器不再有预先授权的按钮与 IPC；不会把 TUI、子代理、自动队列或恢复输入当作新的人手动任务。无候选返回明确空结果，不创建 guest。
- `desktop/src/main/browser-control.ts`：按实际线程/轮次/调用核验；`list` 仅列来源候选（未读网页正文）；`observe` 带候选 ID 可选择或在两次动作间切换。保留一个动作槽，引用分配不跨标签重用。Stop 注销整个绑定，在动作调度前复核状态，已发动作可能无法撤回，不自动重试。
- `browser-control-dom.ts`：固定隔离世界程序，根页面短引用和有界可见内容，不读字段现值、存储、Cookie、其他窗口或 iframe。指针是装饰；页面可能遮挡它；停止状态只信工作台。公开页不注入 click/input 事件，同页锚点滚到存在的目标；完整公开链接由主进程 `ordinaryPublicLink` 判定后原标签原生浏览，保留既有公／私网络限制和跨 origin 拒绝，不声称所有网站的 GET 或脚本无副作用。含查询参数和明确敏感路由的公开链接不自动访问。
- `src/desktop_display.rs` 临时追加临场工具声明，保持固定模型前缀、持久工具目录与协议回执隔离。已发送的模型请求不能撤回。直接打开 URL 由[显示目标](desktop-open-in-cba.md)接入同一真实任务与停止边界；打开本身不读取页面。

## 复验入口

Mac 的隔离测试均使用本机合成模型、临时 Git、两个不含账号的 loopback 页面和真实 Electron，不使用用户历史。构建匹配的 sidecar 后，在 `CodebaseAgent/desktop` 运行：

```sh
npm run sidecar
npm run build
node --test test/browser-control.test.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-control-check.mjs
```

先创建绝对临时目录。可设置 `CBA_RENDERER_OUTPUT` 保存实际 guest 合成的指针截图。工具接入、主进程作用域与网络生效以实际 E2E 为准；测试中的只读截图和受控夹具调整不是产品侧接口。

可选一次性公开 HTTPS 回归：给上面的 Electron 命令设置 `CBA_QA_PUBLIC_HTTPS=1`，使用匿名的示例页和 IANA 公开文档，不对它们发送账号、表单或模型内容。默认验证可离线复跑本机合成模型和假页面。原生 Windows/DPI、真模型自主挑选与服务端缓存命中须分别验证，不从合成模型或宿主检查外推。

Mac ARM64 真 Electron 与 Rust：实际聊天请求无需二次确认；空候选不访问网页；本机点填滚动、125% 缩放指针像素、同轮列出并换标签、旧引用不能跨标签、换会话不抢焦点、窄窗停止、遮挡/手动刷新/关闭及回环跨端口重定向有回归。真实公开 HTTPS 一次性覆盖 example.com 读取及 IANA 同源原生链接跳转后再观察；确认普通站点按钮、表单写入、跨区链接和已识别的凭据页面不进入操作闭环。Stop 后同一轮新请求不再声明工具，下一次手动发起独立取得能力。
