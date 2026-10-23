# TUI共享几何收敛交付

2026-10-23，用户在架构梳理后要求开始结构整理。修改前版本为`c8d8af3`；目标是保持现有画面与交互，减少后续间距调整需要同步维护的坐标规则。当前动作仍由[STATUS](../STATUS.md)拥有。

## 交付范围

- `MainLayout`具名表达header/body/dock/input/help，保留原屏幕预算及帮助区候选检查。
- 输入测量和最终裁剪继续分两阶段；`InputGeometry`拥有背景、提示符、正文、反馈、底部提示与光标几何。`input_content_width`是测量、绘制和键盘的共同正文宽度规则。键盘从最近绘制外框派生宽度，无第二份可独立修改的宽度状态。
- `TuiRegions::conversation_content`统一正文矩形，供换行缓存、视口高度、绘制、活动动画可见范围、鼠标内容行定位使用。滚动条及区域焦点继续使用外框，阅读锚点算法不变。
- 保留编辑器所有权、重绘顺序、五行上限、反馈裁剪、低窗口与弹窗例外；输入点击仍只恢复焦点。没有迁移弹窗外壳或调整消息内部视觉数值。

两块完成后进行只读轻量复核，未发现阻塞项。特别核对了期望高度与最终裁剪不能合并、滚动条外框不是漏迁移、待发区域的相同数值不应绑定输入宽度。

## 验证

- `cargo test --bin codebase-agent tui::`：250 passed，0 failed，6 ignored。
- 新增两项回归覆盖非零原点正文、中文宽字符、缩放后的编辑移动与绘制光标、输入边缘点击及小窗口失效区域清理。既有三语、反馈挤压、阅读锚点、活动展开和滚动条回归通过。
- 修改前后分别设置`CBA_TUI_SPACING_OUTPUT`为工作区临时目录，显式运行`cargo test --bin codebase-agent export_tui_spacing_baseline -- --ignored --nocapture`。原版导出使用同一测试过滤但未限定bin；均仅有该导出测试被执行。
- 11组JSON解析后完整相等：三语宽/窄问答、空白、运行与待发、错误、多行输入、语言弹窗。比较覆盖单元格字符、前背景色、粗体、文本行和区域坐标。临时样例位于工作区`tmp/spacing-before`与`tmp/spacing-after`，不提交重复图片；可由原提交和当前实现按同一导出命令复现。历史已归档样例仍保留原时点内容。
- `cargo fmt`及`git diff --check`通过；`scripts/dev-install.ps1 -Language zh-Hans`构建安装成功。

本轮没有调用真实模型。离线画面对照和交互回归用于证明结构整理保留行为，不替代后续视觉方案的真实终端体验确认。能力入口见[界面能力](../capabilities/tui-conversation.md)，当前责任见[交互架构](../architecture/interaction.md)。
