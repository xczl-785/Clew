# CBA 主界面视觉对齐 3B：会话标题查找

基线 `4732b59`，[主界面计划](../../practice/cba-desktop-codex-visual-plan.md) B2 的有限改动。目标是厘清范围和结果身份，不增加查找能力。正文内查找、技能面板、原生目录选择器、归档、会话持有、模型选择和接入仍保持原来流程。

- Codex 官方区分[打开旧会话的查找](https://learn.chatgpt.com/docs/projects#organize-projects-and-chats)和[单对话内查找](https://learn.chatgpt.com/docs/reference/commands#search-past-chats-and-find-in-a-chat)，部分版本会匹配正文和分支。未找到可靠同态的已匹配／无结果浮层图。这里只借主标题和项目身份、清楚的空状态与作用域。CBA 仍只查已载入的活动会话标题，旧会话仍须按原游标显式加载，不扫正文、分支或归档。

路径候选另有[同态独立验证](codex-main-visual-stage3b-path.md)，不以静态候选截图代替 Enter 插入闭环。

## Mac 同状态对照

同一隔离 Dev Electron 与真实 Rust（非预览网页）比较 1200×800 浅色、680×700 暗色。前后各 2 组/4 图，另一轮补测焦点与最后一页边界。临时测试项目和会话 ID，不是用户数据。

| 场景 | 代表图 |
| --- | --- |
| 两个项目有同名会话，所属项目完整置于第二层 | [旧](codex-main-visual-stage3b/before-01-wide-light-duplicate-titles.png) · [新](codex-main-visual-stage3b/after-01-wide-light-duplicate-titles.png) |
| 标题中无匹配，不因正文出现同词而扩大范围 | [新](codex-main-visual-stage3b/after-02-wide-light-body-only-not-a-match.png) |
| 早期命中只有原游标显式加载后才可见 | [旧，加载前](codex-main-visual-stage3b/before-03-narrow-dark-older-before-explicit-load.png) · [新，加载前](codex-main-visual-stage3b/after-03-narrow-dark-older-before-explicit-load.png) · [新，加载后](codex-main-visual-stage3b/after-04-narrow-dark-older-after-explicit-load.png) |

同名结果用已存的项目和会话身份打开，正文中的测试词没有误命中；Rust 第 45 条游标加载 4 条后，仍保留查询并选到原第 49 项 ID。最后一页过后再无“加载更早”按钮、Tab 仍封在弹窗、Esc 回到唤起位置且未发送。项目长副名不吃掉标题，也不横向溢出。加载文本只依据当前请求和是否有已载入页，不推断磁盘错误；隔离 renderer 桥的延迟和拒绝已定向测试，真 IPC 同态不将其传为磁盘失败；不能从没有匹配推出所有项目均已查全。实际磁盘失败、Windows 与真实账号不属本轮验证范围。
