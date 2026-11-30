# CBA 主界面视觉对齐 4：Git 审阅先看到代码

[主界面规划](../../practice/cba-desktop-codex-visual-plan.md) B10，基线 `4a8878b`。只调选中文件、列表及范围栏的垂直空间；维持真实已登记本地工作树相对 HEAD，包括暂存、未暂存与未跟踪。没有还原 Codex 所特有的范围选择、Last turn、暂存、提交、撤销、PR 或工作树创建。

[公开真实 Mac 审阅图](https://images.flaviocopes.com/codex-guide/review-diff.webp)支持“较紧的文件标题、计数靠边、差异占主要空间”。图选择 Last turn，而[官方审阅说明](https://learn.chatgpt.com/docs/code-review?surface=app#what-changes-it-shows)还有 Unstaged 等其他视角，均与 CBA 口径不等价。本批仅借可见阅读层级。固定「未提交」不伪装成可切换范围，截断后的真实增删数仍标为预览。

有选择时尽量让文件身份、状态和既有动作同一标题带，审阅区变窄才换行。已有列表仍显式开/关，在 680 类窄窗的已选态减少列表高度，仍可滚动、仍可键盘选文件，不重置审阅/对话的分割比例。代码字号、展开与折叠、行反馈加到草稿和原权限不变。不为了参照图重做审批、子代理或用量；没有同态的新状态可照搬，原能力作为功能回归。

## 实机对照与停止条件

相同隔离 Dev Electron 与 Rust/Git、相同合成仓，从 `4a8878b` 隔离前后，均各 6 图。基线 5 组，终版新增独立比对门禁共 6 组通过。此处对照 Electron 内容区，不测 Windows 或外部编辑器的安装态。

| 状态 | 证据 |
| --- | --- |
| 680×700 浅色，相同长路径既暂存又未暂存，名单打开、代码从零滚动 | [旧](codex-main-visual-stage4/before-01-680-light-stacked-first-screen-same-long-file.png) · [新](codex-main-visual-stage4/after-01-680-light-stacked-first-screen-same-long-file.png) |
| 1200×800 暗色，鼠标将并列审阅实际拖到 262px | [旧](codex-main-visual-stage4/before-02-1200-dark-review-dragged-to-262.png) · [新](codex-main-visual-stage4/after-02-1200-dark-review-dragged-to-262.png) |
| 继续如实区分无可显示内容与部分预览 | [二进制](codex-main-visual-stage4/after-03-680-dark-binary-safe-state.png) · [截断](codex-main-visual-stage4/after-04-680-dark-real-truncated-untracked-preview.png) · [非 Git](codex-main-visual-stage4/after-06-680-light-real-non-git-directory.png) |

该 680 真窗从首屏 1 行到 3 行完整代码（不数块头或说明）；可视代码区高 49→80 逻辑 px。262px 审阅区由悬停才能得知的范围变为固定可读，仍是文字，不是选项。没有许诺每个文件数、列表和截断组合都固定增加 2 行；模拟密集列表的同态另有 1 行收益，不牺牲已有导航继续追像素。

真正的暂存/未暂存、新文件、二进制、截断、非 Git，代码区滚动、长行换行、150 行分页、反馈 Escape 回原行及接受后仅进入草稿均通过。过程中没有写测试仓的 Git index、工作树、配置或调用模型。没有改审批与子代理、用量语义，也没有挪动分割线和权限。

## 本轮跨页面回归

- 字面的 `npm run dev`（设置 S1 5 组）验证打开真实登记项目、目录/配置位置、快捷键、中央归档和原 ID 恢复、Ariadne 模型入口及暗色预览。在相同候选再跑 `settings-preferences-dev`（8）和 `desktop-experience-check`（5），发送与排队/插话、可信中文组合、真实审批允许、查找、流式滚动和累计用量重启读取均通过。
- 前版及只叠加此次两文件在**同一隔离源构造**下，`desktop-context-check --dev` 各 7 组通过。包括左下权限、独立用量、上下文环、真实压缩、冷重启恢复同一会话和新的预估。独立开发路径两次冷重启后的首条模拟字符未入输入框，按原测试记录为环境/焦点差异，未更改产品以绕过测试，也不把两次失败算全过。真正阅读内容未用私人配置或付费账号。
- `desktop-check --visual-baseline --verify-polish` 在前版和候选都通过真实审批与大 diff、标题检查，随后都等待早已替换的模型下拉框而停，**不算通过整套旧测试**；现 App 的模型入口由实际 S1 单独验证。31 项 Node、格式、TypeScript 和 27 组独立浏览器渲染回归均通过。
