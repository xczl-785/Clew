# CBA 设置页内的信息布局对照

目标是已具备功能在每一页的实际位置和视觉层级，不重做用户已认可的设置导航壳和 Ariadne 模型接入。因此同一动作的作用范围、API Key、权限、通用偏好、配置来源、归档分页和恢复继续沿用 CBA 真源。此文不把 Codex 某版新功能视作 CBA 的遗漏。

| 页面 | 可见参考与证据边界 | CBA 校准目标 |
| --- | --- | --- |
| 工作区与目录 | [较新 Mac 通用设置实拍](https://images.flaviocopes.com/codex-guide/settings-general.webp)、[Worktrees 实拍](https://images.flaviocopes.com/codex-guide/settings-worktrees.webp)、[独立配置实拍](https://get-apikey.com/docs-assets/codex-desktop/codex-desktop-open-config-toml.png)。相邻任务，Codex 不存在等价的 CBA 工作区／来源组合页；后两图来源非官方，安装版本不明。 | 左侧名称和说明、右侧真实路径和动作，项目身份与配置来源各自分组；窄窗完整值可见，不显示虚构的 Git 管理、编辑或开关。 |
| 快捷键 | [Mac 暗色真实截图](https://www.testingcatalog.com/openai-updates-codex-and-prepares-remote-control-feature/)证实搜索与命令/键位表同宽、键位固定列；[官方说明](https://learn.chatgpt.com/docs/app/settings#keyboard-shortcuts)证实同时支持按名称与键序查找，旧截图未显示后增的物理采集模式。 | 搜索直接接列表，不在数据之间插大段说明；保留 CBA 键入/粘贴查询、真实键帽、结果为空和焦点。没有改绑、按键捕获或全局键位变化。 |
| 已归档会话 | [Mac 26.608 公开现场](https://github.com/openai/codex/issues/27362)虽为错误案例，顶部正常区域证实搜索在左、真实筛选在右；只参考完好区。[OpenAI 当前帮助](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)的正常行图证实标题/日期在左、次级动作在右。 | 现有标题筛选和明确项目选择在同一内容区，保留当前项目、已加载范围、无结果、分页及同 ID 恢复。没有 All chats/Cloud、全库查询或删除操作。 |
| 通用 | [官方通用项](https://learn.chatgpt.com/docs/app/settings#general)与 [Mac 通用实拍](https://images.flaviocopes.com/codex-guide/settings-general.webp)给真实分组与左文右控。 | 现有发送键和运行中跟进按使用场景读；不加防休眠，也不修改发送/插话/排队。 |
| 桌面外观 | [OpenAI 官方亮暗实图](https://learn.chatgpt.com/images/codex/app/themes-side-by-side.webp)和[外观示例](https://learn.chatgpt.com/docs/app/settings#appearance)给真实大顺序。 | 保留主题和双列预览、正文/代码独立字号与已有圆环开关。范围不同，不加主题字段或覆盖已通过的两列样例。 |
| 权限与执行 | [Mac 通用实拍](https://images.flaviocopes.com/codex-guide/settings-general.webp)给真实分组行，Codex 权限选项与 CBA 不同。 | 新会话共享默认和只读信息清楚分开；不把当前会话未报告伪成默认权限。保留原生确认和会话权限边界。 |
| 模型与接入 | [已验收的 Ariadne 流程](model-connection-astra6-delivery.md)才是这一页的直接来源。 | 仅对照与统一外壳相邻的页面观感；模型/服务主体、状态、行内受保护 API Key、旧 env 兼容保持。 |

## 同状态检查（Mac，基线 `c9aa338` / 本批）

独立复核使用实际 Electron 渲染和 Rust sidecar；两版同一构造方式，种入同样的两个测试项目、配置和假会话。1200×800 浅色、680×700 深色各关键状态，总计两版各 7 页、11 张。没有读取个人窗口、配置、会话、模型账户或真实密钥。下列是重拍的最终代码，不是中途候选。

| 场景 | 前后截图 / 最终状态 |
| --- | --- |
| 宽窗工作区，工作区与配置来源共用值栏 | [旧](codex-settings-content/before-01-wide-light-workspaces.png) · [新](codex-settings-content/final-01-wide-light-workspaces.png) |
| 窄窗暗色工作区，字段和完整路径上下排 | [旧](codex-settings-content/before-09-narrow-dark-workspaces.png) · [新](codex-settings-content/final-09-narrow-dark-workspaces.png) |
| 快捷键，键序搜索与表格同宽 | [旧](codex-settings-content/before-02-wide-light-shortcuts.png) · [新](codex-settings-content/final-02-wide-light-shortcuts.png) · [窄暗无匹配](codex-settings-content/final-10-narrow-dark-shortcuts-no-match.png) |
| 归档，搜索/项目选择同工具栏，不推测其他项目 | [旧](codex-settings-content/before-04-wide-light-archives-match.png) · [新](codex-settings-content/final-04-wide-light-archives-match.png) · [未选工作区](codex-settings-content/final-03-wide-light-archives-empty.png) · [窄暗无匹配](codex-settings-content/final-11-narrow-dark-archives-no-match.png) |
| 其他评估页面 | [通用](codex-settings-content/final-05-wide-light-general.png) · [外观](codex-settings-content/final-06-wide-light-appearance.png) · [权限](codex-settings-content/final-07-wide-light-permissions.png) · [Ariadne 模型](codex-settings-content/final-08-wide-light-models.png) |

搜索框宽边与键位表边缘等宽（仅差 1 px 边线），名称与键帽按列。归档未选时搜索同位但禁用，不查项目；选择后可用，有匹配和无匹配都保留相同工具栏。680 暗色、正文/代码实际 22 px，用含空格和中文的长路径测试四个真实位置，四个值均可完整换行，不遮住复制按钮，无横向滚动，配置文件字节不变。模型页的内容区几何与改前一致。

通过真实 `npm run dev` 的 [设置 S1 验收](codex-settings-s1.md) 路径，工作区路径与本机改名、快捷键查询与键盘焦点、归档真实分页和同 ID 恢复、无跨项目串读、外观预览和模型入口 5 组通过；原设置 Dev 回归 8 组通过，覆盖 IME、发送、插话和排队、权限只读、偏好重启和归档。使用隔离本机回环样本，不代表 Windows、真实 Keychain/云服务或全部 Codex 状态验收。
