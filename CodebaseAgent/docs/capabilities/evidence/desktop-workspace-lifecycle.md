# 右侧工作区标签闭环 V1

## 范围与职责

用户确认 V1 先接文件/差异，再接现有边界内网页。单一交付分支 `feature/cba-right-workspace-tab-lifecycle`。原暂停 fix 只作参考，不整体合入。

- `open_in_cba` 增加 `presentation: background | show`（默认后台）和文件 `line`，返回稳定标签 ID。打开、选中、面板呈现、内容加载、网页可操作性分别报告。
- `workspace_control`：`query`，或 `activate/close` + `tab_id`。只控制文件、差异、浏览器；终端/首页/文件树只列不控。来源会话由真实手动输入绑定，不由模型提供。
- 原 `RightWorkspace` 保有唯一标签表和选择；其同步状态写入与 React 渲染分离，使回执拿到实际注册 ID。文件/差异视图只报告自身加载状态；隐藏未读文件为 `unloaded`。主进程以实际浏览器状态覆盖网页就绪/失败和操作资格。Rust 仍负责来源、文件权限与有界请求，不复制标签表。
- 既有浏览器 lease 是单次动作/DOM 引用，不是标签本身。导航使文档引用失效；同 Guest 同 origin 新文档可替换已有候选，不能加入另一个来源。超时撤 lease 而不丢标签，未知动作不改成成功。
- 展示阻挡时不更换已有选中页。打开仍可成功；激活回 `not_presented` 和原因。不会绕过窄窗、设置、审批或隐藏；当前选中且可见的工作台不要求系统或 DOM 键盘焦点。原生最小化与恢复见下文。

不做外部文件、HTML执行、新浏览器动作、指针、终端控制、重启恢复或跨会话控制。用户可以关闭终端，但 Agent 的通用关闭不能代为停止进程。

## 验证结果（2026-12-04）

Mac 原生 Electron + 匹配 Rust，隔离仓库、配置/历史和本地受控模型。没有使用日常凭据、停止用户应用或修改验收工作区。测试证据在开发区忽略目录 `local/qa-right-workspace-v1/`；测试代码本身入库。

- `cargo fmt --check`；`cargo test --lib desktop_display::tests`：5/5。
- `npm run sidecar`、`npm run build`、`npm run typecheck`；改动文件 Prettier 与 `git diff --check`。
- `desktop-display.test.mjs`、`workspace-lifecycle.test.mjs`、`browser-control.test.mjs`、`browser-preview-url.test.mjs`、`workspace-files.test.mjs`：20/20。包含未知/空参数、原手动 scope、一次性回执、数组中 `null` 拒绝、超时不删候选、同身份同 origin 文档替换。
- `test/e2e/desktop-display-stdio-check.mjs`：真实 Rust STDIO 发布工具、同 input 路由、明确文件展示参数、回执隔离及重放拒绝通过。
- `test/e2e/workspace-lifecycle-check.mjs`：9 组完整流程通过。文件打开/激活/复用并跳第 2 行；工作树差异；浏览器后台/显式展示复用；同 origin 完整文档导航后原 ID 可重读且旧引用失效；原生刷新保留 ID；失败页面仍在 query 但 operable=false，browser list 不包含；设置、窄窗、后台会话保留原选择；终端只列元数据，激活/关闭拒绝；跨会话 ID 无效；末页关闭收起，重开同路径使用新 ID，旧 ID 不会关闭新页。显式展示不夺聊天编辑框焦点。
- `test/e2e/desktop-display-check.mjs`：原 10 组展示回归通过，包括来源 A/前台 B、真实审批后的精确差异、后续修改不污染既有差异、symlink 拒绝、真实 Stop、重定向 origin 边界和 linked worktree。
- `test/e2e/desktop-browser-control-check.mjs`：不启用公网的完整 12 组回归通过，包括双标签操作、会话隔离、设置/最小化、Stop、DOM 替换、刷新、关闭、跨 origin、首轮 draft、受控重定向取消和窄屏。原刷新测试更新为新契约：旧动作 `observe_first`，同原 ID 重新 `observed`，而非移除标签。

上述 Node/Electron 测试用独立 `CBA_QA_TMPDIR`。需要走前台展示分支的脚本使用已有 QA 开关 `CBA_QA_CONTROL_FOREGROUND=1`，只覆盖隔离进程的前台信号：初轮原生窗口报告未聚焦而 DOM 有焦点，被当时的焦点门禁阻断。后续已按下文把焦点与呈现资格分开。这些结果不证明远程 Mac 的真实系统前台激活、Windows 原生表现或真实付费模型的自主工具选择。

## 显式展示与窗口焦点

基线 `efc682e` 的原生 Mac 回执复现：工作台可见且未最小化，DOM 编辑框仍有焦点，但 `BrowserWindow.isFocused()` 为 false，显式激活回 `not_presented / window_unfocused`。现在 main 只使用同一存活窗口/工作台文档的可见性，renderer 仍须确认当前来源会话、未遮挡、实际面板和目标页，回执前 main 再确认原生窗口未隐藏/最小化。不改变通知前后台、网页权限或真实焦点。

复验使用 `test/e2e/workspace-lifecycle-check.mjs`，不替换原生或 DOM 焦点信号；有界合成会话、同源 Rust 和 Electron。文件后台准备不展开；显式激活和复用同一标签、定位第 10 行保留编辑框；后台复用带行号不滚当前文件；同 ID 浏览器展示、设置/窄窗/跨会话阻挡、原生隐藏不唤醒。远程 Mac 未接受测试窗口的最小化请求；最小化仅通过受控 `isMinimized` 状态验证，未修改焦点信号。早于原生隐藏的 renderer 回执由 `desktop-display.test.mjs` 定向覆盖。截图只含合成数据，保存在独立开发区的 `local/qa-right-workspace-v1/`。不将 DOM 键盘焦点等同于系统焦点，Windows 原生待验。

## 最小化时接受显式展示，恢复后显示原标签

基线 `67dfa59` 的同版 Mac Electron/Rust：先确认系统窗口真正最小化，再显式新开网页或激活已有页。页面仍可后台观察、点击，计数到 1；展示回执却只有 `window_not_visible`。恢复时，原本关闭的右栏没有打开，原本打开的右栏仍选旧标签。用户手动选目标才看到原页面。对比用户提供的 Codex 实测，恢复后右栏已显示点击一次的页面；截图不能确定其最小化过程中的内部实现。本修复对齐恢复后的可见结果，不复制对话网页卡。

修复后，最小化时回执明确接纳恢复展示 `presentation_pending:true`，仍保留旧选中及 `panel_visible:false`。同一真实任务后台读取、点击和结束后，用户自行恢复窗口，原标签自动选中并按现有右栏布局显示。原生 Guest ID 和文档未换、计数仍为 1、隔离服务器只收一个 GET；后台打开、其它会话和已关闭目标均不复活或自动开栏。恢复仍为窄窗时不打开新覆盖层，也不在稍后拉宽时重放该请求；原有窄窗自动收起和恢复规则仍有效。未由工具激活操作系统窗口，未放宽隐藏截图、网页权限或 Stop。

相关复验（独立测试目录，搭配同版 Rust sidecar 及已构建的 Electron）：

```sh
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-workspace-minimized-presentation-check.mjs
```

Windows 手动复验：从最新 `master` 重建并启动，使用无敏感内容的本机计数页。在窗口正常时交办打开、操作并在右栏展示，然后在打开前最小化。等任务完成后自行恢复，不再次点开或刷新，右栏应显示原标签的已修改计数；只让 Agent 后台验证时不应自动开栏。改版 Windows 原生未实测。

## 两个用户案例与证据边界

1. **展开却仍选旧标签。** `show` 不再依赖“面板原先关闭”才选择，已打开/复用的目标也会明确选中。后台请求和展示受阻仍保留原选中。新 E2E 在文件选中且面板已打开时后台准备 Browser，再 show 复用同 ID，核验选到 Browser 且焦点仍在聊天输入框。
2. **页面还在，Agent 列表却丢失。** 旧 `2f770fa` 主进程在单次动作超时调用 `closeTab`，把仍存在的候选也从任务表删掉；完整文档导航也混用了该清理。以该 SHA 原始主进程模块在独立临时目录跑相同超时测试，`action_outcome_unknown` 后列表实际为 `[]`，回归断言红。新单测绿，真实本地双文档 E2E 得到 `action_outcome_unknown → query 同 ID → list 同 ID → observe 新文档 → stale_reference（旧引用）`。未知动作仍然未知，不自动重试。

这证明并修正了可复现的身份/文档生命周期混用，不等于复现了用户 Windows 上的每个现象。可选公网回归本轮尝试失败在 `https://example.com/` 首次加载（未获得就绪 Guest），未进入 IANA 段；不能声称真实 IANA 同一路径已通过。

Windows/真实 IANA 手动复验：拉取含本波的 `master`，在 `CodebaseAgent/desktop` 重新构建匹配 sidecar 后启动。保留 Browser 1，另开 Browser 2 到 `https://www.iana.org/domains`；在同一正常手动任务让 Agent 先 query/list 明确 Browser 2 ID，再 observe 并点击页面正文的 `The DNS Root Zone`，它应在同 origin 进入 `/domains/root`（标题 `Root Zone Management`）。无论该次回 `action_issued` 还是 `action_outcome_unknown`，后续 query 应仍列 Browser 2；若加载成功，list/observe 应能按原 ID 重读新页，旧文档 reference 不应继续有效。顶栏 `Domains` 指回 `/domains`，只用于复核用户原现场，不作为跨文档通过判据。如未载入/失败，query 应报告其状态而非抹掉标签。不要通过额外“授权”按钮、重开任务或新建重复页规避原问题。

## 交付边界

开发分支可交付协调合主，Windows 和用户原现场待验；原暂停提交不整体合入。未扩展浏览器动作或 Agent 终端；未修改用户运行进程、验收工作区或本地保全 QA。
