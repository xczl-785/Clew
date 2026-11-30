# CBA 主界面视觉对齐 1：侧栏、会话行和标题

这是[主界面规划](../../practice/cba-desktop-codex-visual-plan.md)的 A1–A3、A6。基线 `e39ef16` 已含新设置排版；主界面相关生产代码与 `c9aa338` 相同。仅整理已有动作与状态在客户端的版式，不改变使用和权限边界。新设置、正文、输入卡、Ariadne 模型接入、原生窗框与 Git 审阅具体内容不在这批改动内。

## 可见参考和取舍

| 观察对象 | 可见原版 | 采用范围 |
| --- | --- | --- |
| 侧栏和分组 | [OpenAI 实际 Mac 演示 R1](https://openai.com/index/introducing-the-codex-app/)：全局入口在顶部，随后是低强调项目分组。 | 取消与动作竞争的横幅，将现有入口和项目/会话分层。CBA 仍显示实际已登记项目，不引入 Codex 远程、云任务或新建多目录的操作。 |
| 会话行与触发位置 | [OpenAI 归档说明真实会话行 R3](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)：整行 hover，标题和行尾各有固定角色。 | 用自身已选、运行、待审批状态和菜单，保持原有 TUI 占用语义。R3 只证明行尾结构，不证明整个菜单内容或 Codex 归档规则；共享归档不是删除，也不停止运行。 |
| 标题与右侧工具 | [OpenAI Mac R8](https://openai.com/index/codex-for-almost-everything/)及[公开本机审阅 R9](https://images.flaviocopes.com/codex-guide/review-diff.webp)：会话标题、弱项目关联与靠近的 `…` 可视上属于一组，工作区域工具另列。 | 左边显示当前会话标题及已有项目，右边只放当前真正可用的工作区/会话工具。公开版本与缩放不同，不将截图当作原生窗框尺寸、深浅色或窄窗行为的证明。 |

动作仍由 `WorkbenchNav` 与既有会话操作控制；鼠标或键盘选择某行与展开整个项目彼此独立。长标题可以省略，操作位和真实状态仍可读取/点击；进入菜单或离开浮层不应发送消息。只在已经持久化的会话提供这些动作，不更新进度时假造完成、不将关闭侧栏解释为切会话。

## Mac 真窗口同态验收

实际启动独立源树的 `npm run dev`，在隔离 HOME 和应用数据中使用真实 Rust 及模拟本机回环模型，合成两个工作区、真实持久化会话和临时测试文件。基线取 `c9aa338` 的主界面，归档样本、未发送草稿、中文改名和运行路径在候选按同一脚本复现。基线通过 4 组/7 张，最终通过 5 组/8 张；下列保留代表画面。没有改动真实用户工作区、生产配置、Keychain 或实际运行进程。

| 可验状态 | 前后证据 |
| --- | --- |
| 1200×800 浅，两项目独立展开，三条真实会话，后台流式；草稿仍未发 | [旧](codex-main-visual-stage1/before-01-wide-light-three-threads-background-running.png) · [新](codex-main-visual-stage1/after-01-wide-light-three-threads-background-running.png) |
| 两条不同的整行 hover/选中效果，固定行尾，键盘菜单 | [hover](codex-main-visual-stage1/after-02-wide-light-unselected-hover.png) · [菜单与焦点](codex-main-visual-stage1/after-03-wide-light-row-menu-keyboard.png) |
| 长中文标题真的走共享改名，真实待审批和后台运行并存 | [旧](codex-main-visual-stage1/before-05-wide-light-distinct-real-approval-and-running.png) · [新](codex-main-visual-stage1/after-05-wide-light-distinct-real-approval-and-running.png) · [Tab 到行后显示「待批」](codex-main-visual-stage1/after-08-wide-light-keyboard-focus-status.png) |
| 680×700 暗，同一会话及草稿，侧栏抽屉打开和返回 | [打开旧](codex-main-visual-stage1/before-06-narrow-dark-sidebar-open.png) · [打开新](codex-main-visual-stage1/after-06-narrow-dark-sidebar-open.png) · [关闭旧](codex-main-visual-stage1/before-07-narrow-dark-selected-workbench.png) · [关闭新](codex-main-visual-stage1/after-07-narrow-dark-selected-workbench.png) |

- 侧栏标题列在示例宽窗由 120 逻辑 px 到 140，待审批发生前后仍是 140。运行与待审批形状不同，从 Tab 可见中文、辅助技术可读；系统减少动态只停旋转，不掩盖正在运行。
- 光标行和选中行可分别观察；项目折叠不更换已选项目/会话或草稿。Tab、Shift+F10、方向键和 Esc 进入、关闭及回到原控件，按 `⌘B` 折回窄窗时恢复原输入焦点，审阅仍可开关。菜单实际收藏、取消、改名及归档，归档结果与原 Rust ID 一致，没有顺带发送。拒绝审批后测试文件字节不变，没有串到另一项目。
- `npm run typecheck`、格式检查、31 项桌面 Node 测试通过；独立 renderer 浏览器回归 27 组通过。样本只验证 macOS 的 Electron 内容区，不宣称 Windows 原生窗框、真实联网模型、Codex 不可见状态或主会话正文已改完。
