# CBA 主界面视觉对齐 3A：常用项目和会话表单

这是[主界面规划](../../practice/cba-desktop-codex-visual-plan.md)的常用操作切片，基线 `c95a60c` 已含侧栏、正文、输入及设置。以真实 CBA 既有动作整理表单的视觉路径，并不新增项目删除、自动工作树、全局搜索或写入权限等能力。

[OpenAI 官方 7 月 23 日实拍](https://learn.chatgpt.com/docs/whats-new#july-20-24-2026)的 `Create project` 可核实左侧标题、同一字段轴、右下并列取消/主动作。它是多目录创建示例，不是 CBA 改名或移除的同态证据，因此只借结构。[官方归档帮助](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)的会话 hover 图仍只证明按钮靠近行尾，不尝试复刻未经核实的完整菜单。改名和移除实际对象、状态回焦及失败语义以 CBA 真流程为准。

原则上不额外更改已获认可的设置页、Ariadne 模型接入，或 Codex 没有同态实图且 CBA 已有明确作用域的全局/正文查找，不凭截图片段扩大范围。取消和关闭不会保存，移除只变桌面列表、从同一目录重开恢复，不删除目录、实际会话或草稿；项目名称只在本机，持久化会话标题仍与 CLI/TUI 共用。

## 同态 Mac 验收

同一隔离夹具的 Dev Electron 45.5 与真实 Rust，前后各 5 组、7 图。下面是复制入库的代表：

| 状态 | 代表图 |
| --- | --- |
| 1200×800 浅色，现有项目名已选中，可直接修改 | [旧](codex-main-visual-stage3a/before-01-wide-light-local-project-name.png) · [新](codex-main-visual-stage3a/after-01-wide-light-local-project-name.png) |
| 1200×800 浅色，会话共享改名保留原 ID | [旧](codex-main-visual-stage3a/before-02-wide-light-shared-thread-rename.png) · [新](codex-main-visual-stage3a/after-02-wide-light-shared-thread-rename.png) |
| 680×700 暗色，实际项目名、路径、不删除的说明和防误触 | [旧](codex-main-visual-stage3a/before-03-narrow-dark-remove-safe-default.png) · [新](codex-main-visual-stage3a/after-03-narrow-dark-remove-safe-default.png) · [重开后原草稿](codex-main-visual-stage3a/reopened-original.png) |
| 680×700，真实运行中的项目仍拒绝移除 | [旧](codex-main-visual-stage3a/before-07-narrow-light-remove-blocked-by-real-writer.png) · [新](codex-main-visual-stage3a/after-07-narrow-light-remove-blocked-by-real-writer.png) |

85 字中英文项目名与已登记的完整路径可在窄窗内换行，和另一项目相区分。移除初始焦点在标题，Enter 不能误触移除，Esc/取消回原按钮；项目改名只改变桌面本机显示，Rust 查到改后的会话仍为同一 ID。移除冷重启后生效，重新打开后原路径、会话 ID、历史字节和草稿还在，另一项目未受影响。实际运行的另一项目拒绝移除，取消弹窗后其 Rust 活动继续并正常结束；并未把拒绝显示成成功。

本机另外通过字面的 `npm run dev` 与设置 S1 5 组，构建、类型、格式、31 项 Node、27＋9 组隔离 renderer 验证通过。保留现有模型／思考浮层：实际布局已是右侧触发器上方、名称左和勾选右，为匹配单个标题不动已验收模型与搜索。没有使用真实用户资料、远程模型或测试 Windows；这批只借相邻表单结构，不宣称找到 Codex 的移除/改名同态表单。
