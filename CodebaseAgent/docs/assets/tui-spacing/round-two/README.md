# 第二轮视觉对照

维护说明：本轮展示 HTML 与顶层专用示意 SVG 已退役；真实 `current/`、`implemented/` 样例和复现脚本保留。当前讨论见[对话设计稿](../../conversation-design/index.html)。下文为历史阶段记录，展示链接指向 Git 历史；旧脚本会重建已退役展示文件，仅用于历史复现。

打开[index.html](https://github.com/xczl-785/AgentLab/blob/56e7d5d/CodebaseAgent/docs/assets/tui-spacing/round-two/index.html)查看8组已确认的设计对照。左侧是修改前真实字符缓冲，右侧为设计示意；交付后真实渲染在[implemented](implemented/index.html)。

生产渲染基于`e8913af`；本轮只为已有显式忽略的样例导出测试增加窄屏过程、窄屏语言弹窗和宽屏多行输入三种fixture。14组原始JSON/SVG在`current/`，没有使用真实模型、会话或凭据。正文有意使用中英混排。

重建修改前资料须使用`637770c`版本，在工程根设置`CBA_TUI_SPACING_OUTPUT=docs/assets/tui-spacing/round-two/current`，运行`cargo test --bin codebase-agent export_tui_spacing_baseline -- --ignored --nocapture`。当前实现使用同一命令但输出到`round-two/implemented`，不可覆盖`current`。然后运行`python docs/assets/tui-spacing/round-two/verify.py`重建页面并核对实现。

设计变换由`build.py`拥有：删除指定的角色与正文间空白行，保留消息与Markdown内部其他分隔；过程状态缩进两列；无错误语言弹窗由16行改为11行、居中并增加内容左侧两列，元信息与选项、选项与帮助各隔一行。多行输入及已滚出角色标题的窄屏问答保持原样。脚本断言非装饰文字未丢失或重排，消息/过程变换不改底部区域；弹窗标题与边框原样搬移、内部文字完整保留。

弹窗实际实现时需按内容测量，而不是直接修改现有固定高度（原实现会按高度隐藏元信息）；错误、三语及极低窗口要另做行为回归。过程状态的定位也应依据内容几何，不能将示意稿固定行号带入生产代码。浏览器每格10×20像素，只用于相同字体下的相对比较，不能代替真实终端验收。

验证：显式导出测试1项通过，构建脚本内容保留断言通过；独立无头Chromium检查16张图片加载、页面脚本与原尺寸开关，620像素页面无横向溢出；已查看宽屏消息和弹窗的截图。没有修改运行时样式或重新安装程序。

上述为准备阶段证据。实施阶段253项TUI测试通过、14组真实渲染已导出；`verify.py`核对8组设计场景，仅允许窄问答的滚动条比例变化、窄弹窗缩小后露出原底层模型与输入文字。空白单元格前景色不构成可见差异。极窄窗口缩减横向留白，保留可辨识选项；见[交付记录](../../../archive/2026-10-23-tui-visual-delivery.md)。
