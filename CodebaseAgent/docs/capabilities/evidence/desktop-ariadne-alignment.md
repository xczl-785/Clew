# 本地桌面：从 Ariadne 核对输入与会话体验

> 本页保留早期布局交付证据。2026-12-04 工作下拉的「凭据待确认」折叠组已按新需求退役，当前语义与复验入口见[工作模型可选性](desktop-model-picker-availability.md)。本页旧截图和旧包脚本只用于历史对照，不作为当前候选行为断言。

## 实物与范围

对照 CBA GUI `a7831bf`（实包产品 `7fc1aa0`，不是早期下拉）与 Ariadne 已核对远端 `main` 的 `921008a0d42700321e8d81a90f834cccf82f5bf5`；本机旧 `885a01d` 仅用于识别差异。Ariadne 是个人助理，源码是界面底稿，不是 CBA 的行为或功能真理源。CBA 继续以既有配置、CLI/TUI 与 Rust 契约为准。不依赖 Ariadne 源树、账号、资产、服务或数据；不改 Windows 窗口。

用户截图是 CBA 的浅色模型菜单：展开「凭据待确认（133）」后，红框圈的是该组内部的短滚动条。只露一整条加第二条标题，下方弹层仍空着。截图只有菜单裁片，不能推出全窗尺寸或 OS。原件不进入仓库。

| 部位 | 可复用 / 可借鉴 | 必须适配或不搬 |
| --- | --- | --- |
| 输入框 | `web/components/ConversationComposer.tsx` / `web/conversation.css` 的单外框、上文本下工具、左右分组、发送为小圆形主动作；两端阅读轴约 760px，底部边距和空态要克制。 | Ariadne 没有 CBA 首发项目／权限／「＋」；CBA 的 Shift+Enter、中文输入合成、文件候选、脚本工具、停止／插话／已排队都沿原契约。窄窗不搬 Web 固定间距或浅色主题。普通已释放历史能直接发送，不再造中间接管。 |
| 模型与思考等级 | 最新 `web/components/ModelPicker.tsx`、`web/model-picker.css` 有同一行的两个独立锚点；模型统一滚动，搜索固定；等级是简洁已选项。旧版居中模态已不代表 Ariadne 现状。 | CBA 保留共享默认与缺凭据分组、不把可用和未证实混合；不搬 Ariadne 全局 `assistant-main` 工作选择、账户认证、自动刷新服务目录、在线模型管理或其按会话应用语义。标签不能冒称当前运行配置。 |
| 侧栏与会话切换 | **只对照 [Codex 官方桌面实图与项目分组说明](https://openai.com/index/introducing-the-codex-app/#work-with-multiple-agents-in-parallel)**。配色克制、选中单行、项目下缩进会话；CBA 已有这些基础，不为对标另加一条图标栏。 | 不把 Ariadne 侧栏作为结构、组件或样式来源；Codex 的其他产品入口和云功能也不搬。保留 CBA 多项目独立展开、实际运行/待批状态、草稿、归档/恢复与移除项目。 |
| 正文/长回复 | `web/components/Conversation.tsx` 的翻页可见条锚；`AssistantPane.tsx` 选中文字暂停自动拉到末尾。采用相同原则保住真实 CBA 阅读位置，而非按总高度猜。 | 不搬个人助理气泡/头像、成功工具输出过滤、记录跳转和等待话术。CBA 工具、审批、输入与任务照旧运行；不新持久化阅读状态、做虚假等待或重写消息协议。 |
| 弹层 / 设置 | `ProjectDeletion.tsx` / `RepositorySettings.tsx` 的安全焦点与区分正文、主次操作；适合借密度，不是等价页面。 | 保留 CBA 锚定菜单、阅读查找、审批、归档/项目移除、技能和子记录的特有动作及安全默认；不搬工作树删除、远端绑定、整页五分类或相应占位。 |

独立把最新 Ariadne 原组件和 CSS 放进无账号、假数据和 fake API 的 Chromium 夹具，实际检查了 [820 明色模型菜单](desktop-ariadne-alignment-images/reference-model-820-light.png) 与 [思考等级](desktop-ariadne-alignment-images/reference-effort-820-light.png)。它的模型菜单 320×370 CSS px，思考菜单 154px 宽；进入搜索和 Escape 返回有实测。筛到唯一不可用时它的搜索会向下跳约 231px，所以 CBA **不**搬该收缩行为。示例八项是夹具声明，不是所有模型支持的统一档位。本证据不声称登录、完整 Ariadne Web 或 CBA 真窗通过。

## 思考档位由谁决定

改前有两种断点：桌面把推理放进模型菜单底部；Rust `desktop-data` 只返显式 Custom 档位，忽略已有受支持的其他来源。不要从模型名字、容量数值或 Ariadne 选项推断。需要区分关闭、服务默认、仅启用与真正的强度等级。共享配置改变的是该 profile 的后续轮，不改变已启动的运行快照。当前桌面没有可证明的已连接 profile 身份时，不用全局默认冒充该线程当前等级；对会话来源也不作假设。

### 实际生效边界

| 操作 | 生效范围 |
| --- | --- |
| 输入框的模型 | 仅未连接时选本对话首次发送或下次续写启动用的模型，不改共享默认；失效不静默回退。已连接时不热换。 |
| 输入框的思考等级 | 未连接时针对该视图所用的 profile，写共享设置；不是临时覆盖或只改这一条对话。已连接时没有可证的会话 profile/档位时只提示可去设置，不用共享默认冒充本会话。 |
| 设置的默认模型 | 标明共享模型与接入状态，保留 CLI/TUI 共享；更新默认不自动改已选覆盖、正在运行的轮和草稿。配置可写不代表凭据可用或服务响应过。 |
| 思考选项来源 | 显式声明、CBA 对精确模型/协议/官方入口已有的参考、或同账号登记和同模型的可信本地缓存；无证据就不提供可选档。保留关闭、服务默认、按能力的只启用（例如 MiMo）和有强度的选项的区别。查看不打开账号、不刷新在线目录、不查询 API；写入仍经过同一版本校验。 |

Ariadne 设置把「模型与接入」分层，并单分用量；CBA 只取清晰分组与就地表述，不搬项目隔离的服务、账户和凭据 UI。CLI/TUI 继续使用已存的模型配置；当前运行快照在已有轮开始时确定，不因外部选档而改变。独立 Rust loopback 测试在同一连接保持首轮 `low` 在途，经桌面设置 CAS 改 `high` 后，第二轮的真实请求才采用 `high`，另一份配置及共享默认不动，旧版本写被拒绝。

### 上下文与用量不是一个数据

Ariadne 的圆环吃 `ConversationStatus.context`（最近输入容量估计及运行限值），不是历史累计。CBA TUI 从 runtime 收到 `ContextTokensMeasured` 的 `tokens` 和 `input_capacity_tokens`，后者是当前运行设置下给输入的容量，不等于型号标称上限。现有 stdio 观察投影只提供事件类型和 thread/session/turn 身份，不提供两个数字或恢复快照；因此 CBA Desktop **第一批精修**不显示占用/剩余百分比，不据用量反推，不造开关。`/usage` 保留这条主会话历史累计及最近一条已记录请求，明确不是上下文、账户余额或花费。

现有有序压缩事件可以可靠反映当前会话正在压缩时，显示「正在压缩上下文」，不改协议，不持久写新历史、不妨碍审批。会话、轮次、调用必须匹配；成功、失败、收尾、结束或断开清提示，不把一条压缩诊断当作整轮失败。

## 交付验收标准

- 同一冻结 Mac 本地包、相同工作区和 133 个合成不可选模型复验：固定搜索和外框，展开只滚一处，足够多的结果可见；窄宽、主题、键盘焦点和 Escape 不干扰实际发送或忘掉草稿。
- 只有 CBA 可证的档位显示为可选；验证不同 profile 和无证据服务、权限与版本冲突，以及实际发送的下一轮参数。不得用筛选/选择行为间接执行一条消息。
- 选中历史文字时流式输出不抢滚动；向上加载较早历史以可见锚为准，仍能主动回最新。TUI 真实锁和原 ID 接续保持，Windows 原生和系统级输入法未测时单列。


## 最终 Mac 包与复跑

`24b2e78a2161a6ec1a84552ce637a527ede7001e`，asar `9f5139ec7bd7138b0c78f57e3369af1f06d68fc51b622b0f69bd41126e693efc`，随包 Rust `4294422ff0d43bd4cf379cadb2f157943a0d12f676adc1ab4c370f2536ae43a3`，macOS arm64 本地签名校验通过。A/B 用同一隔离程序入口、主题与 133 个合成缺凭据配置，无账号或真实模型。

| 窗口 / 场景 | 基线 | 通过候选 |
| --- | --- | --- |
| 1330×838 亮 · 全缺凭据 | [原版](desktop-ariadne-alignment-images/before-1330-light-133.png) | [精修](desktop-ariadne-alignment-images/after-1330-light-133.png) |
| 820×680 暗 · 全缺凭据 | [原版](desktop-ariadne-alignment-images/before-820-dark-133.png) | [精修](desktop-ariadne-alignment-images/after-820-dark-133.png) |
| 680px 暗 · 全缺凭据 | — | [精修](desktop-ariadne-alignment-images/after-680-dark-133.png) |
| 明色思考菜单／窄暗设置 | — | [思考等级](desktop-ariadne-alignment-images/after-1330-light-reasoning.png) · [模型与权限设置](desktop-ariadne-alignment-images/after-settings-narrow-dark.png) |

- 原版缺凭据内层高 56 CSS px，首屏 1 整项；第一轮去掉嵌套滚动后是 3 整项。最终三个尺寸均用 294 CSS px **一个**结果区，先看到 7 整项，滚后 9 整项；筛选从多行到一行或零行时，外框与搜索均 **0 CSS px** 位移。普通混合列表优先显示可用模型，也能滚到未确认完整组；Escape、方向键/Enter、外部点击与草稿经实际应用窗口核对。
- 真实 Rust 验证选项源与凭据状态相互独立（4 项）。当保存的等级无能力证据，只读而不伪造可选项；合法的配置变更不意味着缺凭据模型可启动。绑定真实连接后不冒称该轮档位。另有接口 14 项、合成同账号目录 1 项、真实 stdio 改档 1 项。
- 长回复的并发翻页锚定与选中文字，在隔离 Chromium 的针对性测试里由基线 **1468 CSS px** 漂移降为 **0**；真正用户入口的独立 Mac 流式阅读/分页亦通过，但不把隔离浏览器里的竞争注入当物理 UI 事件。浏览器工作流 27 项、输入框 12 项。Mac 基础 11、输入栏 7、查找/用量/审批 5；R1 的同代码生命周期 14、抽屉 5。

桌面目录中运行 `node test/e2e/desktop-model-density-check.mjs --fixtures "$PWD/test/e2e" --packaged <Mac-App-Executable> --artifacts <临时证据目录> --no-default --narrow`，混合版用 `--mixed`，基线用 `--baseline`。另运行 `node test/e2e/desktop-reasoning-check.mjs` 传同样 `--fixtures / --packaged / --artifacts`；缺凭据默认场景加 `--missing-default`。设存在且隔离的绝对 `CBA_QA_TMPDIR`。系统中文输入法与 Windows 未实测，不从 Mac 和 DOM 合成事件外推。独立视觉复核无阻塞：固定单轨、作用域只显示一次、设置模块分清。已知长缺凭据项在窄面板可能显示相同前缀，完整名仍可查看；后续可让同原因组共用说明，非本轮新功能。文档仅此批的行为，上下文计量见[独立小批](desktop-context.md)。
