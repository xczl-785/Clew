# Desktop UI 地基迁移 · Wave 1

默认隔离工作台可运行，三栏与窄屏抽屉路径通过。仅推进 `refactor/desktop-ui-foundation`，不合 master、不替换应用。LC 已授权连续推进余下 Wave，最终统一审计。

## 迁移

- WorkbenchNav、SessionSearch、ConversationTitle、ConversationFork、窗口 chrome、尺寸拖动及 App 主壳迁移到统一标准件、语义 Token 与 Tailwind。
- 删除 `nav-polish.css`、`windows-chrome.css`、`desktop-preferences.css`；旧 CSS **29→26**，护栏旧发生项 **266→258**，数据圆环精确例外仍1，无新增豁免。
- Fork 原生 select 改 Radix，导航 icon SVG 改 Lucide。保留原类名、数据属性与ARIA行为钩子。
- 实测发现并修复：菜单打开重命名对话框时延迟回焦抢输入焦点；窄屏旧抽屉捕获 portal 焦点；同层侧栏覆盖关闭按钮。使用现有焦点归还语义与明确 drawer-control 层，不新增业务流程。

## 实跑

Apple Silicon Mac、真实 Chrome DOM、合成项目与隔离预览，不访问日常数据或真实模型。

- typecheck、preview:typecheck、build、preview:build、check:ui-boundaries 均退出0。
- shell **212/212**，renderer 单元 **62/62**，默认 preview **11/11**。
- 新增导航无旧CSS独立浏览器夹具 **7/7**：标题省略、键盘/右键菜单、搜索成功/失败/空、重命名忙态/失败/选中文本、取消/移除、70轮分叉选择及窄窗、深色状态tooltip。
- 真实 App 装载测试：项目hover/Tab目标、无提前开会话/发消息/草稿丢失；右栏420→870→1392，拖动/全宽退出/Esc/方向键/窄屏隐藏恢复；390px抽屉内Radix菜单和查找对话框焦点/Esc回归均通过。
- Windows chrome 独立实际DOM几何测试通过：系统caption inset/inline、拖动区、抽屉/模态禁拖、全宽右栏与退化路径。该测试不是Windows原生运行。
- 浅深截图检查：导航层次、三栏、标题省略、选中态与文字对比正常。未用测试数量替代视觉检查。

证据归档：本机工程收尾记录 `2026-12-29-Clew-UI-Foundation/Wave1`，包括门禁日志、导航截图、默认预览截图与SHA256清单。

## 未验

未重跑原生 Electron/Rust sidecar、真实账号/模型、Windows、实体手机与输入法。分叉原生E2E选择器已适配Radix，本波其完整native流程未跑。最终统一两遍独立审计尚未开始；不把技术验证当LC验收。
