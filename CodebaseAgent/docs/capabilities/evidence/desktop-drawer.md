# 窄窗侧栏：防止遮罩下误发

范围是实际覆盖工作区的侧栏抽屉。在不超过 750 renderer px 且侧栏已打开时，背景对话（含审批／输入／发送）、审阅和通知暂免交互，键盘焦点留在侧栏及其关闭开关；打开先聚焦导航地标，误按 Enter 不会点按钮。Esc 优先关闭活动行菜单或原生弹窗，再关闭侧栏并恢复触发位置。选择已有会话关闭时不打开新的写者。关闭前景后原草稿仍在；未取消后台任务、自动排队或修改 Agent 权限。窄窗审阅只是上下分区，不阻断对话；宽窗侧栏及审阅仍可并行使用。

## 复核

独立 Mac 图形会话，签名目录候选 `c11498a` 的 asar SHA-256 `c0909664228f38153fe8a9b03f134f08ac5552fcaa1b0317240f438c3198a264`，随包 Rust `fc2a512f38b52cd3bce88d058abe290e848a0c3dbad2587ab7a419d31e60acca`。合成 Git 项目、本机模型，无真实账号。除预先指定合成的系统目录选择结果，点击、键盘、变窗与实际 Electron／Rust 直通。

真包 **5/5**：710px 普通审阅仍可键入；侧栏前景时 Tab/Shift+Tab 循环，Enter/⌘F 不触发后台，服务端未收到任何意外请求，原草稿未变；Esc 逐层关闭，回焦后原稿实际只发送一次；选择历史收抽屉且没有打开写者；跨回 820px 恢复键盘编辑。另旧工作台浏览器测试 16/16、查找 9/9（新断言先验证 ⌘F/Ctrl+F 不越层，再验证关闭后原查找及输出落点）。

[710px 遮罩](desktop-drawer-images/01-710-modal-sidebar-with-review.png) · [820px 恢复输入](desktop-drawer-images/02-820-docked-sidebar-restores-compose.png)。原始基线错误见[视觉一期](desktop-visual-stage1.md)；此修复不意味着 680px 首屏 diff 能读到第一条改动，也不是 Windows 复核。

复跑：进入 desktop 目录、使用专用临时目录 `CBA_QA_TMPDIR`，运行 `node test/e2e/desktop-drawer-check.mjs --fixtures "$PWD/test/e2e" --packaged /absolute/path/to/Contents/MacOS/CBA\ Desktop --artifacts /absolute/isolated/evidence`。
