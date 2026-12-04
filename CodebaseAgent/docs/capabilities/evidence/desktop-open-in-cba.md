# Agent 显示目标｜证据

## 普通预览地址与动作是两层

普通开发目标可以直接打开带常见有界展示参数的回环 URL（例如主题、语言或分页），或打开文档目录下的设置章节。原已符合条件的地址不收紧。新增参数不是任意查询：重复键、凭据、跳转/业务操作参数、敏感路由和局域网地址仍拒绝；回执给出 `browser_target_blocked` 与 `address_policy`，不要求用户改写原消息或追加许可。旧地址、后续响应、页面内容和按钮从不产生权限。旧刷新/截图用的严格地址条件不随普通预览扩大。

Mac 同版 Electron/Rust 的 `desktop-browser-task-workflow-check.mjs` 走普通开发目标和真实编辑审批；本机两个 URL 实际打开、观察、点击和重读。打开回执不虚报已读取。地址拒绝反馈、其他回环端口重定向及 Stop 有独立用例；V3 原截图/刷新资格未放宽。设 `CBA_RENDERER_OUTPUT` 可另取右栏真实呈现的合成 Guest 像素，这不代替 Agent 的真实截图回执。公开 HTTPS 目标仍按原网络判定；Mac 对公开文档的尝试被原网络层判为私有目标，只验证了失败回执，未声称已从公网读到该页。Windows 和真实模型自主选择待验。

## 实现与边界

- `src/desktop_display.rs`：桌面 STDIO 明确启用后，仅在根 Agent 会话发布 `open_in_cba`。拒绝多余参数、跨目录路径、越权文件和超期/取消请求。不能传项目 ID、工作区、快照内容或命令。回执只表达呈现状态，永久为 `content_loaded: false`；精确差异仅取该轮真实 `get_turn_diff` 或确认为精确的 `apply_patch` 回执。未找到记录时直接拒绝。
- `src/app_server/server.rs` 与 `desktop/src/main/desktop-display.ts`：使用实际线程、会话、轮次、调用与活连接；一次性回执、有界等待。过期、断开、取消和重复不重放。现有文件工作区再查实际目录、路径、链接和文件类型边界；Git 工作树重用现有识别。
- `desktop/src/renderer/index.tsx` 与 `RightWorkspace.tsx`：文件和更改在**原有**工作区作用域打开。新草稿获得真实线程 ID 后仍保留原工作区；无论用户正在看哪一页，原处的请求都可处理。没有前台跳转；当前可见宽窗可被动展开分栏，不抢焦点，已开面板保留用户选中的标签。窄窗、对话切换、正在审批或应用不在前台不会自动遮盖用户当前内容。后台原会话在返回并打开右栏时可看到标签。
- 网页从已经认领的原始工具请求直接交给 `BrowserPreviews.openForTask`；渲染器只能回传真实请求 ID，不能替换地址。该操作与浏览器 Agent 使用同一手动任务权限和 Stop。允许普通公开 HTTPS；手动 Desktop 任务也可直接打开符合地址规则的本机回环开发页，无需原消息点名或用户先打开。初始自动导航及重定向钉住原 origin，独立分区与地址/证书/网络校验不变。回执为复用或开始导航，不读网页，失败在标签中有明确状态；不会打开终端、外部浏览器或调试端口。

## 复验入口

在 `CodebaseAgent/desktop` 构建匹配的 Rust 可执行文件和 Electron 前端：

```sh
npm run sidecar
npm run typecheck
npm run build
node --test test/desktop-display.test.mjs
CBA_QA_TMPDIR=/absolute/disposable/test-dir node test/e2e/desktop-display-stdio-check.mjs
CBA_QA_TMPDIR=/absolute/disposable/test-dir node test/e2e/desktop-display-check.mjs
```

将绝对临时目录预先创建。两个 E2E 均使用隔离用户目录、临时 Git 仓库和本机合成模型，不调用账户或付费 API。可用 `CBA_QA_PUBLIC_HTTPS=1` 加一次匿名 example.com 的真实导航。复验范围包括首次会话成为真实线程后切到另一会话、草稿/焦点保持、异页去重、仿造消息和越界拒绝、真实编辑审批与精确轮次快照、本机和公开网页直接打开、原会话复用、误入其它本机端口和 Stop 的精确边界，以及独立 Git worktree 的更改页面。原生 Windows 与使用真实模型决定何时调用，需单独验收。

Mac ARM64 的开发态真 Electron：新入口 6 组，另以 `CBA_QA_CONTROL_FOREGROUND=1` 控制窗口前台判断，实际验证当前宽窗分栏出现且焦点仍在输入框；这不等同验证真实 OS 前台切换。旧工作区/审阅 6 组、文件 4 组、浏览器 5 组、终端 5 组通过。桌面 shell 36 项、关联宿主单测 12 项、Rust 定向 3 项及 app-server 21 项通过。本轮未改变打包、系统窗框、原生网络策略或日常安装。

直接打开回归（Mac ARM64，真实 Electron + Rust）：本机在原会话开页而另一会话的草稿和焦点不动；准确同地址复用不增加请求；原版验证了同会话手动打开的本机 origin，并因当时的条件拒绝未点名的新本机 origin；现在普通网页动作不再要求点名。凭据地址和跨 origin 重定向仍拒绝。受控延迟原生准备时点「停止网页操作」没有发 HTTP 请求、没有迟到标签；导航已发起时停止并阻断同轮再次打开，保留不相关标签。匿名 example.com 真实 HTTPS 可直接载入，工具仅回报发起、不回网页素材。浏览器控制、手动浏览、文件、终端、差异与 STDIO 的既有入口均复验；原生 Windows 和真实模型选择仍需另验。
