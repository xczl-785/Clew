# Agent 显示目标｜证据

## 实现与边界

- `src/desktop_display.rs`：桌面 STDIO 明确启用后，仅在根 Agent 会话发布 `open_in_cba`。拒绝多余参数、跨目录路径、越权文件和超期/取消请求。不能传项目 ID、工作区、快照内容或命令。回执只表达呈现状态，永久为 `content_loaded: false`；精确差异仅取该轮真实 `get_turn_diff` 或确认为精确的 `apply_patch` 回执。未找到记录时直接拒绝。
- `src/app_server/server.rs` 与 `desktop/src/main/desktop-display.ts`：使用实际线程、会话、轮次、调用与活连接；一次性回执、有界等待。过期、断开、取消和重复不重放。现有文件工作区再查实际目录、路径、链接和文件类型边界；Git 工作树重用现有识别。
- `desktop/src/renderer/index.tsx` 与 `RightWorkspace.tsx`：文件和更改在**原有**工作区作用域打开。新草稿获得真实线程 ID 后仍保留原工作区；无论用户正在看哪一页，原处的请求都可处理。没有前台跳转；当前可见宽窗可被动展开分栏，不抢焦点，已开面板保留用户选中的标签。窄窗、对话切换、正在审批或应用不在前台不会自动遮盖用户当前内容。后台原会话在返回并打开右栏时可看到标签。
- 网页在来源会话以地址建议呈现；必须点击，才委托现有浏览器标签。无新增网络权限、浏览器操作、终端、外置浏览器或调试端口，不跨重启；普通消息仿造工具格式没有效果。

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

将绝对临时目录预先创建。两个 E2E 均使用隔离用户目录、临时 Git 仓库和本机合成模型，不调用账户或付费 API。真实 Mac 入口复验包括首次会话成为真实线程后切到另一会话、草稿/焦点保持、异页去重、仿造消息和越界拒绝、真实编辑审批与精确轮次快照、带点击许可的网页零提前请求，以及独立 Git worktree 的更改页面。原生 Windows 与使用真实模型决定何时调用，需单独验收。

Mac ARM64 的开发态真 Electron：新入口 6 组，另以 `CBA_QA_CONTROL_FOREGROUND=1` 控制窗口前台判断，实际验证当前宽窗分栏出现且焦点仍在输入框；这不等同验证真实 OS 前台切换。旧工作区/审阅 6 组、文件 4 组、浏览器 5 组、终端 5 组通过。桌面 shell 36 项、关联宿主单测 12 项、Rust 定向 3 项及 app-server 21 项通过。本轮未改变打包、系统窗框、原生网络策略或日常安装。
