# 设置页的 Codex 视觉对齐

从 `master 22f81da` 的实际产品布局起步；不改变 [CBA 设置能力与权限边界](desktop-composer-settings.md)，不重做已采用的 Ariadne 模型接入子页面、输入框上下文环、主会话侧栏。视觉候选 `2a9f53d` 已收拢到长期 GUI 分支 `feature/cba-desktop-gui`，源码运行，不打包、不自动合主。

## 参考和证据边界

- [Codex 官方亮暗 Appearance 窗口](https://learn.chatgpt.com/images/codex/app/themes-side-by-side.webp)是真实外观图，呈现设置壳、内容列、主题行、预览、独立字号；是早期版本的拼图，不宣称等于现版同窗口像素。
- [OpenAI 帮助中心归档行截图](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)是真实新归档行裁图，支持标题日期左、动作右、细边圆角，不把裁图当成整个界面。保留 CBA 的打开/恢复，不增加删除。
- [General/Permissions 公开实拍](https://kltng.github.io/2026-dci-workshop/session_03/images/codex-desktop-settings-general.png)和 [Keyboard Shortcuts 暗色实拍](https://www.testingcatalog.com/openai-updates-codex-and-prepares-remote-control-feature/)仅作为桌面排布参考，非官方、非当前同版同尺寸。前者证实图标栏、居中内容和相邻权限行；后者证实命令/键位表头、固定列和键帽。不同版本中新增的搜索、改绑未移植。
- [桌面设置](https://learn.chatgpt.com/docs/reference/settings)与[快捷键](https://learn.chatgpt.com/docs/app/commands#keyboard-shortcuts)用于核实项与作用范围；文字说明不是视觉实拍。当前已安装 Codex `26.1120.50957` build `30866` 只读结构对照：主内容外宽上限 `48rem`（内嵌 `42rem`）、普通水平边距 `20px`、组内行横 `16px`/纵 `8px`、按可用宽度处理换行。没有把任何不公开的实现复制到 CBA，没有打开用户已登录窗口；也没有把自己重画冒充 Codex 实拍。

## 逐屏映射

下表记录用户认可的外观基线；后续加入工作区与配置来源、键位查询和归档筛选，见 [S1 独立验收](codex-settings-s1.md)。

| 对齐对象 | 从旧实现换成的布局 | 明确保留 |
| --- | --- | --- |
| 设置壳 | 取消左栏额外大标题，返回在顶、图标加紧凑分类，中性选中；正文列在可用区域居中、仅一份页面标题 | 默认入口、模型深链、标签键盘导航、返回原焦点、不重绘主工作台 |
| 通用 | 发送与跟进两行同组，左名称与说明、右动作；组内弱分隔 | Enter三档、插话/排队、默认与持久化不变 |
| 外观 | 主题选择同排靠右，下面用已有语法与差异色的双列代码预览；独立字号紧凑值控件、短开关行 | 系统/亮/暗、字体范围、独立字号、复位与圆环显示；预览只使用固定本地样例 |
| 快捷键 | 命令/键位列与键帽，紧凑对齐；没有可用的搜索、改绑、重置时不画 | 当前机器真实按键与只读性质 |
| 归档 | 工作区作为列表选择项；精简归档项，标题/日期左、现有动作右 | 只查显式选定项目、分页、打开只读、恢复原 ID；不增全局扫描或删除 |
| 权限与来源 | 将可写默认和只读事实分为真实分组；标签和值对齐并保持异常说明可见 | CBA 原生授权确认与档位；当前会话未报告，不把默认当实际权限或照搬 Codex 模式 |

## 本机开发版视觉复核

同一台 macOS，用隔离工作项目、真实 Electron、原 Rust sidecar 与本地合成模型。CBA 基线与本分支各采 `1200×790` / `680×700`、浅/深 5 页；同一状态对照**是 CBA 前后**，不把不同版本的 Codex 公开实图说成同设备、同尺寸真窗。无屏幕裁切冒充面板。下表精选中性焦点对照：

| 页面 | `22f81da` 基线 | 新设置壳 |
| --- | --- | --- |
| 通用 · 宽/浅 | [修改前](codex-settings-visual/before-general.png) | [整组右控件](codex-settings-visual/after-general.png) |
| 外观 · 宽/暗 | [修改前](codex-settings-visual/before-appearance.png) | [主题、双列预览与字号](codex-settings-visual/after-appearance.png) |
| 快捷键 · 宽/暗 | [修改前](codex-settings-visual/before-shortcuts.png) | [命令/键位两列](codex-settings-visual/after-shortcuts.png) |
| 已选项目与一条归档 · 窄/浅 | [修改前](codex-settings-visual/before-archives.png) | [标题日期左、动作右](codex-settings-visual/after-archives.png) |
| 权限与来源 · 窄/暗 | [修改前](codex-settings-visual/before-permissions.png) | [默认与实际信息分组](codex-settings-visual/after-permissions.png) |

宽窗正文实测 `x=300 / 780px` → `x=383 / 728px`，在剩余内容区居中；宽导航 7 项整体高 `324` → `216px`，窄窗七项均可见。通用组两下拉尾边齐，快捷键键帽与固定列标题起点齐。外观补拍 [680×700 浅色双列](codex-settings-visual/after-appearance-narrow.png)：真实样例红删绿增，代码 12→13px 时正文仍为 14px，正文 14→15px 两列仍为 13px，窄窗代码 22px 不横溢；没有读项目、写 Rust 配置或发模型请求。归档及权限截图仅有合成工作项目数据；保留专门的键盘焦点测试，没有为了消除截图蓝框而移除真实控件的焦点提示。

## 功能回归与运行

- 20 组真实 Dev 渲染覆盖 5 页、宽窄和不同主题；键盘换页、每页单一有效内容、无水平破框、回到输入区焦点均验证。额外宽/窄模型接入仍可打开原 Key-only 原生遮蔽空槽，无普通页面密码 DOM，未写凭据、未碰真实 Keychain。
- 8 组设置真 Dev/Rust 复验通过。三档发送、实际合成中文组合事件、原有同轮/下一轮、权限来源只读、字号空值/超界不保存、偏好重启、原归档 ID 恢复继续成立。定向模型和会话状态 34 项、TypeScript 和差异检查通过。
- 不把 macOS Electron/Chromium 结果外推为 Windows、系统输入法候选窗或当前 Codex 的逐像素一致。

在本分支的 `CodebaseAgent/desktop` 执行 `npm run dev` 可试新界面，不需要打包。若旧 CBA 正在运行，准备试新版时请先自行正常退出；同一资料目录有单实例保护。功能复验仍是 `CBA_QA_TMPDIR=/absolute/disposable/scratch node test/e2e/settings-preferences-dev.mjs --cli /absolute/path/to/codebase-agent`；控制台可用 `--artifacts /absolute/fixture-output` 留证，不要指向日常数据根。
