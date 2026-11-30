# CBA Desktop · 本地改动审阅精修

## 实见依据与边界

- OpenAI [桌面应用白皮书第 24 页](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=24)的官方截图里，聊天与产物在同一窗口并排，右栏有固定标签栏和独立内容区。右栏示例是产物，不是完整桌面 diff 工具栏。没有打开本机已登录会话或获取其配置。
- [Code review 官方文档](https://learn.chatgpt.com/docs/code-review?surface=app)明确文件折叠、在编辑器打开、悬停显示行反馈按钮，以及反馈后回到会话。其审阅对象是实际 Git：默认未暂存，有其他索引、提交、分支、最新回合等模式，存在 Git 管理操作。图例 [Remote 移动端审阅](https://developers.openai.com/images/blog/mastering-codex-remote-inline-review.jpg)显示的紧凑文件折叠、低饱和增删行、就地反馈仅作为辅证，不用来推断精确桌面布局。开源 app-server `turn/diff/updated` 公开事件也不是桌面界面依据。
- CBA 只改已有呈现。标题明确「整个本地工作树 / 未提交的更改」：现有实现比较最终工作树与基线，显示自己的修改、Agent 修改、暂存及未暂存、未跟踪文件，不冒充 Codex 默认未暂存或最近一轮。保留原 Git 和 sidecar 接口；没有分支/提交选择模式、Git 写操作、原生按行打开、假 PR 入口或在线调用。反馈只是当前 CBA 对话草稿，不执行、发布或发送。

## 可操作核对

1. 打开审阅、折叠或展开文件清单再选择文件。没有空行假文件；文件状态含文字，不依赖颜色。非 Git、空仓库、空差异、二进制、截断及异常分别显示，不可将已删除/二进制预览交编辑器。
2. 有文本 hunk 时不重复展示 Git 传输头；仍保留元数据变更和无换行提示。审阅头包含文件名、目录、Git 状态和显示中的变化行数，截断计数左侧明标「预览」，不当成完整数。旧/新列从统一差异 hunk 获得，支持文件新增/删除以及 `+++ `、`--- ` 作为实际内容。默认每页 150 行，长行可换行，前/后页不扩大渲染范围。
3. 光标悬停或键盘聚焦单行的「+」；输入框就在该行附近；点「加入对话草稿」后可在原会话输入区继续编辑，须手动发送。Esc 留在 Review 且取消当前行反馈；在已有文字时打开另一行、切文件、翻页和刷新会把焦点留给当前待加反馈，不悄悄覆盖。不影响审批。
4. 旧测试选择器仍有效：`review-file`、`review-open-editor`、`文件差异`。运行 `npm run typecheck`、`npm run build`、`src/renderer/browser-check.mjs` 及真实桌面 `test/e2e/desktop-check.mjs`。视觉与功能结果以最终团队验收为准，不将官方图视为本机复现。

## 实测记录（2026-11-30，macOS）

- `npm run typecheck` 和 `npm run build` 通过。行号回归可复跑：`node_modules/.bin/esbuild test/review.test.ts --bundle --platform=node --format=cjs --loader:.css=empty --outfile=dist/tests/review-test.cjs && node --test dist/tests/review-test.cjs`，3/3（含传输头投影回归）。
- 用隔离 Chrome 运行现有渲染交互检查，实际点击分页、审批、行反馈进草稿与键盘面板调整；宽版 1180×800 明/暗以及窄版 640×570 暗色的审阅布局通过浏览器检查，窄窗已选差异、长行换行与 Esc 仅关闭行反馈也通过。此项使用合成 bridge，与真实 Git/Rust/打包态独立验收分列。
