# CBA 桌面设置：Codex 能力盘点与推进计划

**S1 已获批准实施；阶段与交付结论见 [STATUS](../../STATUS.md)。** CBA 规划基线是 macOS 开发入口、GUI 分支 5b3bc91。保留已认可的[设置外观](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/codex-settings-visual.md)与 [Ariadne 模型接入](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/model-connection-astra6-delivery.md)。[主界面整理](cba-desktop-codex-visual-plan.md)另列，**先做设置**。

**建议第一批做工作区／配置来源、快捷键查询、归档筛选。** 这三件能回答“现在用的是什么目录、配置从哪来、我怎样操作、归档在哪找”，大多只需要整理或复用已有能力。第二批再接有效权限、规则、技能、工具等只读事实。通知、可改键位和高级主题是新桌面行为，单独选，不为凑 Codex 设置页反向开发 CBA 核心。

## 版式与证据等级

- **现行官方**：[桌面设置](https://learn.chatgpt.com/docs/app/settings)确认通用、外观、键位、通知、个人规则和归档；[键位](https://learn.chatgpt.com/docs/app/commands)、[通知](https://learn.chatgpt.com/docs/notifications#configure-desktop-notifications)、[Git 开发设置](https://learn.chatgpt.com/docs/developer-settings#git)、[工作树](https://learn.chatgpt.com/docs/environments/git-worktrees#worktree-cleanup)、[配置优先级](https://learn.chatgpt.com/docs/config-file/config-basic#configuration-precedence)、[归档操作](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)用于核对各项。官方文档或产品示意不等于同一台 Mac 逐屏实拍。
- **可见版式**：[已采设置证据](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/codex-settings-visual.md)列出官方外观示意和公开原版截图；[公开 Codex Handbook](https://downloads.flaviocopes.com/books/codex-handbook.pdf#page=25)第 24–26 页提供 Git/Worktrees 实景补证（第三方，构建号、语言和缩放未知）。当前安装版本只做过只读识别，没有打开用户私有设置、账户或编辑配置，不能把公开版差异说成同版本实测。较新的[第三方通用设置实拍](https://images.flaviocopes.com/codex-guide/settings-general.webp)确实有默认打开目标、非项目任务目录、语言、菜单栏、底部面板；这些未在当前官方通用摘要逐项确认，实拍版号未知。
- **按认可版式添加，不搭设置主页。** 左导航保持低强调，右屏一条内容轴。公开实拍的 Back/Search 固定在左上，Personal/Integrations/Coding/Archived 按需分组；CBA 目前只有七区，不照搬四组或做空页，设置项目增长了再在左上增加查找。采用已有的「组标题→紧凑列表」，每行左侧对象与一句说明、右侧当前值和真实动作；次级事实收进对应分区。明确是「本机偏好／共享默认／当前会话事实／下次启动」，避免在一张表混用，禁止伪开关。

口径：**已有**＝当前 GUI 可用；**直接接入**＝CBA 已有能力或同一个现成桌面动作；**薄读**＝现有底层事实，需加有界只读投影，不能称已有 IPC；**桌面新增**＝不需要 Agent 核心，但仍是新行为，有独立验收；**不做**＝超范围或缺能力。

## 对照清单

| Codex 里有什么 | 现有 CBA 与建议 |
| --- | --- |
| 通用：Enter / 多行时修饰键 / 总用修饰键；跟进默认为插话或排队。现行官方。 | **已有**。保持本机偏好和当前默认，不改队列条目或普通输入；归到通用。输入重排时回归 IME、粘贴多行、平台修饰键。 |
| 防休眠。本机运行时防止 Mac/Linux 休眠。现行官方。 | **不做**。不是样式；无等价桌面生命周期策略，也不新增守护进程。若未来独立做，必须覆盖启动、暂停、崩溃和退出释放。 |
| 非项目任务目录、菜单栏停留和底部面板。公开 General 实拍。 | **不做**。独立任务目录、常驻菜单、底部工具是新桌面/运行行为，不是给无项目发送、系统选目录或设置架子同名换皮；不占位置。 |
| 外观：浅/深/系统，UI/代码字号，差异预览。官方设置图。 | **已有**，另有 Ariadne 环显隐。保留双列预览和现有排版，两个字号独立；不改已认可的模型布局。 |
| 高级外观：强调色、背景/前景、两类字体族、对比度、半透明、指针样式、主题复制与导入。官方设置图。 | **桌面新增**。若要加，先有限调色/恢复默认，检查 CJK、明暗对比和状态色。半透明、任意导入、系统对比度事件不作为首批，不把已有字号说成可自定义字体。 |
| 快捷键：按命令或实际键序搜索，显示平台绑定。现行官方。 | **已有**速查；**直接接入**本机命令名称/键序搜索，不增加 Agent 能力。不列没有入口的终端、浏览器等；查找时不触发正在检索的命令，标清仅在相关焦点生效。 |
| 可重绑快捷键与重置。现行官方。 | **桌面新增**。CBA renderer/主进程固定绑定和 TUI 键位不是同一个 keymap；需要冲突、系统保留、焦点、平台、恢复策略，不把没有注册的命令变成死键。 |
| 通知：完成「从不／后台／总是」；待审批、待回答分别设；OS 授权。现行官方。 | **另行实施桌面版**。仅支持本机、默认关的后台完成／待审批通知，不补发历史，不含正文、标题、路径或审批细节；不增加待回答、声音、CLI hook 或云推送。[能力及平台验证边界](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-background-notifications.md)。 |
| 项目：登记目录、命名、移除、可关联多个目录/主目录。官方项目指南。 | **已有**选/查/登记、本机别名、本机移除；**直接接入**「工作区与目录」整齐展示当前项、路径、普通目录/已知工作树、复制和已有操作。移除不是删目录/草稿；多目录和切换主根**不做**。 |
| 默认打开编辑器/目标。较新第三方 General 实拍，当前官方通用摘要未逐项列。 | **已有**实际审阅文件可打开，优先 VS Code，回退系统编辑器；显示既有行为即可。配置默认是**桌面新增**，必须宿主 allowlist，只对验证的对象和路径，不能给 renderer 任意命令、文件或路径。 |
| Git：分支前缀、force-with-lease、commit/PR 提示、Review Inline/Detached；公开实拍另见 merge 策略、draft PR 与 auto-merge。 | **已有**只读工作树/HEAD 改动、暂存/未暂存与真实行；**直接接入**项目的已知 Git 状态和现有审阅入口，不新增 Git 页凑选项。创建分支、回退、提交、模板、PR、强推**不做**。 |
| 工作树：根目录、自动清理、保留数默认 15；公开图另有先 fetch。官方范围及公开图。 | **已有**选取已存在本机工作树；只显示确认的实际路径和工作类型。创建、迁移、清理与阈值**不做**；不做假的“每次都用工作树”。 |
| 配置：位置、来源、覆盖；Codex TOML 有 CLI、可信项目、profile、用户、系统等层及额外约束。现行官方。 | **已有**CBA 配置路径与只读来源、CLI config path/restore 和 --config、独立的桌面偏好与 TUI settings.json；GUI 默认固定配置，只有已核事实。**直接接入**分开显示并复制已知路径，不显示原文、秘密或账号；不仿 TOML 优先级。 |
| 配置修复和编辑入口。现行配置概念，CBA 有真实窄行为。 | **已有**模型页触发的经原生确认和版本检查的整份共享配置恢复，不是仅恢复模型；可说明影响范围，不重复建绕确认入口。打开配置文件若要做是**桌面新增**固定目标，绝非通用文件 IPC；不做通用 JSON 编辑。 |
| 权限设置与执行。现行官方权限概念。 | **已有**新会话默认三档和主进程放宽确认、CAS；**薄读**实际 Session 的有效文件/网络/命令范围及来源。区分活会话快照、共享默认和具体 Ask；没读到列为「未报告」。不新增可编辑路径/网络/审批规则，不复制 Codex 档位。 |
| 个人规则／AGENTS.md。现行官方。 | **薄读**已加载个人/项目规则的来源、顺序、截断或未加载；底层已有按会话快照和发现，界面无权威列表。不读正文、不写，当前与下次启动分开。 |
| Skills、工具和子方。官方族页。 | **已有**项目技能列表/引用、只读子方；**接入／薄读**现有技能来源、工具模式、并行/子方上限（依实际配置/快照）。TUI 虽有按精确路径的技能启停，当前 GUI 没有同等写入 IPC；工具/子方参数也非可直接接线的 UI，先只读。公开工具不等于能安装 MCP。 |
| 模型、推理、账户、额度。 | **已有**CBA Ariadne 的受保护 API 接入、模型选择、思考级及已有连接兼容。只测不回退；没有经证实的账户权限/现存模型或实际额度不能显示。不要加环境绑定、Key 明文、自动探针、Codex 登录。 |
| 已归档对话：日期与项目、恢复；Codex 部分路径可永久删除。现行官方＋裁片。 | **已有**按项目分页、日期、打开/同 ID 恢复；**直接接入**在认可版式内按已加载标题筛选，写明范围，不为它全量扫描。无永久删、停止并归档、云同步；不能悄悄筛入其他项目。 |
| 语言、Account/Profile、记忆、防误对比。 | TUI 有语言设置，GUI 文字当前主要是中文；**不把 TUI 切语言当桌面本地化**，单独专题。账户、个性画像/统计、云记忆、语音、宠物无通用 CBA 对等，本期**不做**。 |
| MCP、插件、浏览器/Computer Use 权限、终端、远程、组织策略。现行官方。 | **不做**。CBA 固定 Web tool 或内部库依赖不等于通用 MCP；无可接的插件/远程/内嵌终端运行时，不画占位入口或借 GUI 扩权。 |

## 推进与验收

1. **S1：已具备且价值最高。** 工作区和配置来源、快捷键查找、归档筛选。验两项目/普通文件夹/既有工作树、路径缺失、已知位置复制，按动作和键序查与筛选复位、归档分页和原 ID 恢复、窄窗亮暗与键盘。路径/读取异常不泄露配置，不新增 Rust 写接口。
2. **S2：已底层具备，安全薄读。** 当前有效权限、规则、技能、工具事实。设置没有现成信息时不后台启动 Session、走任意文件读取或改变信任；从真实附着的会话投影项目/身份/时点。验未选目录、当前会话/下次会话、配置已变旧会话仍保持原状态、两项目不同、加载失败。若没有确定且无秘密的数据来源，先留「未报告」，不占用功能行动。
3. **S3：可选桌面新增，不算默认交付。** 优先考虑后台通知，之后按需要选固定编辑器、有限主题，再考虑键位重绑；每项说清默认、权限、重启与回退。需要运行时能力、扩权、Git 写、跨端或管理平台的不排入本期。
4. **同态验收。** 保留已通过的设置外壳；Mac 真 `npm run dev`，合成工作区、隔离 HOME，亮暗及宽窄，状态前后和可操作焦点。检查本机偏好、共享配置、当前会话不会串。配置无新增写功能时核对文件不变；假数据不声称实测真实账户，更不能据 Mac 宣称 Windows 通过。

CBA 实证入口：桌面 renderer 的 SettingsPane、SettingsArchives、ModelManagement，desktop-preferences、main/index、main/workspace-review、main/model-settings；Rust 的 app_config.rs、config_store.rs、desktop_data.rs、application_host.rs、app_server/server.rs、project_instructions.rs、tools/approval.rs。配置默认位置、数据与密钥区别见[本地数据指南](../../guides/local-data.md)，改配置或接新接口前按相关行为契约。本文不操作用户真实设置、钥匙串、项目内容或外部模型。
