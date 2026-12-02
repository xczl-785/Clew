# Desktop 执行与子代理观察补齐证据

2026-12-02，基线 `c87fa392`，分支 `feature/desktop-parity-b-activity`。只补既有事实的桌面投影，不修改工具授权、模型行为或子代理控制策略。

## 已验证

- Rust App Server 定向 19 项通过：受控模型＋真实 transport/broker/runtime 的允许和拒绝；排队、审查、执行、审批回执与成功回答耗时；有界参数和结构化补丁；父会话绑定与只读子方查询。
- `subagent_tools::view` 8 项、`desktop_extensions` 3 项、`desktop_data` 3 项通过：驻留/恢复候选、写者变化和读取错误的真实边界；读取不恢复子方、不消费收件箱。
- Renderer 活动/会话单元测试 19 项；shell 25 项；工作树审阅/对话查找 7 项通过。`npm run typecheck`、`npm run build`、Rust debug binary 构建、`git diff --check` 通过。
- `activity-check.mjs` 从真实已构建 renderer 入口运行，回环夹具只提供 wire/data。覆盖工具状态与回执、等待/重试、完成耗时、直接子方搜索及轮询、同名准确 ID、关闭停止轮询。1180px 与 680px、亮暗截图；窄窗等抽屉关闭后截取，检查正文可见、文档无横纵溢出、无页面错误。
- 本轮补丁只来自 `apply_patch` / `get_turn_diff` 的实际结构化结果。与 TUI 一致，不精确的本轮净差异显示不可用，不把其局部文本冒充净差异；这次调用的部分预览有独立警示。原始工具输出保留，不从 `run_command` 猜测。

## 复验入口与材料

从 `CodebaseAgent`：

```sh
node --experimental-strip-types --test desktop/src/renderer/activity.test.mjs desktop/src/renderer/session.test.mjs
cargo test --locked --bin codebase-agent app_server
cargo test --locked --bin codebase-agent subagent_tools::view
cd desktop
npm run typecheck && npm run build && npm run test:shell
CHROME_BIN="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" node src/renderer/activity-check.mjs
```

本次 Mac 临时材料在 `dot-tmp/cba-desktop-tui-parity/b-evidence`：`rust-app-server.log`、`rust-children.log`、`rust-desktop-extensions.log`、`rust-desktop-data.log`、`renderer-units.log`、`shell.log`、`review-find.log`、`activity-check.log`、`b-child-live.png`、`b-activity-1180.png`、`b-activity-680.png`。这是可清理的实施证据，不是产品读取路径。

## 已知边界

- 未使用真实账号、厂商模型或用户历史；未做 Windows 原生/系统输入法验收。这里是 Mac Chromium 真实 renderer 与 Rust 受控链，不等同原生 Electron 或真实模型端到端；统一集成验收另行记录。
- 子代理显示已提交活动，不承诺未提交 token 实时流；离线只读快照与驻留读取明确区分。没有记录的耗时、轮边界、状态或失败原因不推断。
- 广泛旧测试中，system skill 占位正文和 `/mcp` 菜单期待已由集成负责人单独核对更新，不在本分支改写。旧 `browser-check` 的停止后 Queue 期待由 A 组负责按本轮已批准输入语义更新，不将该旧断言当作本分支全套通过。

## 三语显示跟进

同一语言 store 驱动工作树审阅、文件状态/行反馈、对话查找、审批卡片与已有活动详情；仅翻译产品文案。原路径、命令、参数、原因、输出、diff、typed 状态及既有反馈提交格式不作语言转换。`execution-copy.test.mjs` 首次红后通过，验证译文前缀与精确原值分离；额外 renderer 单测及查找回归 22 项通过。

`execution-locale-check.mjs` 使用真实完整 renderer＋测试专用 locale bridge（无生产调试入口），实际切换 English / 繁體中文，1440/980px：展开审批、查找、审阅路径/差异、填写并取消行反馈，检查原文与 typed status 不变、无文档溢出和页面错误。截图 `b-review-{en,zh-Hant}-{1440,980}.png`、`b-approval-find-{en,zh-Hant}.png`。此处不冒称已验证设置持久化语言入口，统一集成 D 的语言设置后另验。

`test-rich.mjs` 11 项在 D 的 `useSyncExternalStore` server snapshot 修正上通过；这条共同桥接修正由 D 分支提供，B 不重复提交。最后 `typecheck`、`build`、中文活动真实 renderer 回归仍通过。
