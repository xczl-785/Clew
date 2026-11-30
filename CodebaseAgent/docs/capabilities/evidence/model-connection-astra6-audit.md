# CBA Desktop 模型接入：Ariadne 独立对照审阅

## 证据边界

- 审阅日期：2026-11-30。此次独立审阅未沿用旧团队的结论或截图验收。
- CBA 基线：`b1d17ec50a663f94a9fd65c9729a5e6b49ba0b61`，工作分支 `feature/cba-ariadne-models-astra6`。以下 CBA 行号均指该基线，不能直接视为后续实现状态。
- 只读参考：Ariadne main `921008a0d42700321e8d81a90f834cccf82f5bf5`。
- 已读工作区 `AGENTS.md`、`CodebaseAgent/AGENTS.md`、`WORKFLOW.md`、当前 `STATUS.md`、相关 Desktop/模型契约。此次任务范围由用户最新限定覆盖旧状态页的活动分支描述。
- 本文第一轮是**源码事实审阅与验收矩阵**，不是运行通过。没有启动真实模型、读取用户配置/密钥、访问系统 Keychain，也没有修改生产源码。
- 实际新版 Mac 包的行为、截图、可用性验收：**待提供包后进行**。单元测试、renderer fixture 或源码断言通过均不能替代实包验收。

## 本轮约束与参考的正确解释

1. 固定 OpenAI API 的普通连接路径应为：连接 → 单个掩码 API Key 输入 → 保存 → 服务已连接；即使没有模型也不能迫使用户先填一个模型 ID。
2. 保存凭据、读取目录、创建/选择模型是不同事实。目录失败不能倒退成“密钥没有保存”。
3. 用户明确普通 GUI 不提供环境变量新建/改绑；旧 env 配置继续读取、运行、按原凭据保留。这是用户覆盖参考的刻意差异，因为 Ariadne 自定义服务编辑器仍有 env 选项。
4. Ariadne 固定服务没有手工“添加模型”按钮：保存后发起 discover，目录成功时自动补 profile。CBA 所需的零模型后“添加模型”路径是 CBA 的保留/目标能力，不可宣称该按钮逐字逐像素来自 Ariadne。
5. 不因审阅发现参考具有其他能力就扩项。ChatGPT OAuth、新厂商、更多协议、安全框架重构及完整选择器重写均不由此审阅授权。

## 独立差异表

| ID | 优先级 | Ariadne 源码事实 | CBA 基线源码事实 | 本轮判断 |
| --- | --- | --- | --- | --- |
| D01 | 阻塞 | `ModelServices.tsx:218–219` 固定服务使用 `simple` 编辑器；`:126–130` 只显示 password API Key 和连接/保存按钮 | `ModelManagement.tsx:497–563` 显示名称、只读端点、凭据来源、env 或另开凭据窗口提示；`:583–637` 还显示首模型/协议/名称/默认 | 不是换文案或 CSS 可以解决；需独立固定服务 Key-only 表单 |
| D02 | 阻塞 | `src/server/model-settings.ts:480–530` service 保存不需要 model/profile；`:524–526` 保存完成后启动目录发现 | Renderer `:292` 必须非空 model；main `model-settings.ts:89` 要 model/protocol，`:318–323` 要 savedProfileId；Rust `model_setup.rs:28,30,496–529` 固定生成/保存 profile | UI、IPC 回执和 Rust 保存必须支持 service-only，不能伪造模型凑协议 |
| D03 | 阻塞 | 已连接依据凭据而不是目录/生成成功；`web/model-settings.ts:6–7`，server `:455–458` | `ModelManagement.tsx:1063–1066` 根据 credentialStatus 分组，但标题 `:1394` 为“已配置”；不能由 GUI 创建零模型已配置状态 | 确认连接状态独立于目录、测试和选择；不声称已完成生成验证 |
| D04 | 阻塞 | `ModelServices.tsx:212–216` 有读取中、密钥已保存但目录失败、重试 | main snapshot whitelist `:192–203` 没有目录状态；renderer 服务行 `:1104–1142` 只有编辑/添加和凭据/端点常驻说明；DesktopAPI `shared.ts:230–244` 无目录刷新 | 要接通真实目录结果和重试；不能仅加一个永远不会由后端进入的展示分支 |
| D05 | 阻塞 | 已连接但零模型仍在模型页显示服务分组与刷新：`ModelSettings.tsx:89–103`；组内 `:79` 显示暂无模型 | `ModelManagement.tsx:1048` 无成员就丢掉分组；`:1116` 仅 members>0 才显示添加模型 | 零模型后必须有可走通的添加/刷新入口，不能进入连接完成但后续无路可走 |
| D06 | 明确用户要求 | Ariadne custom editor `:120–127` 有 env 改绑；这是本轮不照抄部分 | CBA `:538–557` 明确提供 env 新建/改绑，`:140–146` 不支持本机存储时会默认 env | 从正常 GUI 去掉，不删除旧 env 运行兼容；不要失败时引导用户去不存在的 env 表单 |
| D07 | 范围内缺口 | 固定服务已连接动作是更换密钥、断开，`:203–210`；`:233–238` 展示影响并确认；server `:498` 断开保留 profile | CBA `:1105–1126` 已连接动作仅编辑/添加；Rust configure_service `:332–334` 禁止 fixed none；无独立断开接口 | 断开要保留模型/历史，不可等价为删 service 或删 profile |
| D08 | 范围内缺口 | custom 创建顺序 `:39–47` 为名称→端点→协议/方言→模型 ID→Key→等级→容量；默认 Responses `:14` | CBA 顺序为名称→端点→凭据来源→首模型/协议/模型+显示名/默认→折叠等级与容量；custom 默认 Rust providers `:126–130` 给 Chat 优先，renderer `:135–139` 直接取第一项 | 同态对照必须覆盖真实字段顺序和默认值，不能只比较空白弹窗外框 |
| D09 | 保留保护 | Ariadne dirty 不换 draftVersion `:85–90`；409 保留输入，显式核对重试 `:135–142`；server stage 后再次 checked，失败清理 `:503–522` | CBA clean-only 跟版本 `:190–213`；冲突禁提交、显式 rebase `:259–289`；main preflight versioned `:234–238`；Rust checked+ConfigStore CAS | 现有保护不应因 UI 对齐丢失。两步读取后再保存可以保留，不必照抄 Ariadne 一键重试形式 |
| D10 | 保留保护 | 取消 custom modal 不保存；pending 禁关闭 `:29–30,58`；错误保留 draft `:25–36` | CBA Escape/取消仅 !busy 可用 `:482–487,663–675`；失败只置 notice，成功才 stopEditing `:942–954` | 需回归 Key-only 与重排后的 custom 路径，特别“取消系统/共享确认”和保存失败不能落成 connected |
| D11 | 视觉差异 | 参考服务列表“已连接/可连接”；自定义添加按钮在整个列表之后 `:298–315`；普通已连接行不常驻端点/未测试说明 | CBA “已配置”；自定义按钮放在可连接标题同一行 `:1399–1410`；所有保存服务常驻凭据状态与端点 `:1133–1142` | 应明确对齐或记录保留理由；这些会改变卡片密度和信息层级 |
| D12 | 已存在但未纳入扩项 | Ariadne 模型页是目录刷新、可见性开关 `ModelSettings.tsx:59–79`，Picker 按服务分组 | CBA 模型页是默认卡片+编辑/测试；Picker 是当前优先平铺+缺凭据折叠组 | 不把全部功能差异顺带改掉；本轮至少验证新增模型能进入原选择器且失败不更改选择 |
| D13 | 明确边界 | Ariadne custom 有隐藏/显示/删除；固定隐藏服务可重新显示 `ModelServices.tsx:207–230` | CBA hidden service 只读，且 known provider 判断可能另出现可连接行 `:1085–1086,1206–1212` | 历史隐藏配置要纳入兼容观察；非本轮新增完整删除/可见性管理的自动授权 |

## 精确状态与动作核验矩阵

状态必须从真实回执/读回确定，不能从按钮点击或 UI 乐观文案推断。

| 场景 | 初始状态与动作 | 成功/可见结果 | 失败或取消结果 | 必查数据不变量 | 实包状态 |
| --- | --- | --- | --- | --- | --- |
| F01 固定服务未连接 | 空隔离配置→服务→OpenAI API→连接 | 同一卡片下只出现掩码 API Key 与保存/取消；固定端点与协议内置 | 折叠/取消没有写入 | service/profile/default 均不变 | 待验 |
| F02 空 Key | 空字符串及纯空白 Key→保存 | 保存不可用，或明确本地验证失败 | 不弹网络错误，不显示连接成功 | 无凭据/配置/目录写入 | 待验 |
| F03 Key-only 保存 | 输入虚构测试 Key→保存；所有确认通过 | Key 清空、编辑器关闭、服务进入已连接；无需 model/profile | 凭据或配置失败保留输入并给安全错误，不显示保存成功 | 仅凭据引用进入配置；不凭猜测创建 profile，不自动改当前/默认模型 | 待验 |
| F04 已连接零模型 | F03 后目录为空或尚未返回 | 服务仍已连接；模型页有该服务/零模型状态；添加/刷新有入口 | 不能误显“请先连接服务”，不能强制重录 Key | profiles=[] 合法，默认不被伪造 | 待验 |
| F05 保存后目录失败 | F03 成功后目录 503/超时 | 显示“密钥已保存 · 模型列表读取失败”或等价明确区分；重试可用 | 不把已保存 Key 当成保存失败，不回到未连接 | 凭据引用/配置保存保持；旧目录/profile/default 若有均不丢失 | 待验 |
| F06 目录重试 | F05→重试→成功空/非空目录 | 重试中有状态；成功空仍零模型；非空仅按返回事实补模型；错误清除 | 再次失败保留已连接和旧资料 | 不重复保存 Key、不重复创建 service，不发生成请求充当目录 | 待验 |
| F07 手工添加模型 | 已连接零模型→添加→输入虚构模型 ID→保存 | 模型归属原 service，可在原选择器明确选择 | 输入失败或取消保留原零模型状态 | 不要求重新授权凭据，不创建另一 service | 待验 |
| F08 显式选择 | 已有新模型→打开原选择器→选中 | 当前会话/新会话按 CBA 现有作用域采用，并有明确选中反馈 | 选择拒绝保留旧选择和输入；不虚报成功 | 不把 shared default 与当前会话选择混成一次隐式写入 | 待验 |
| F09 更换 Key | 已连接且有模型→更换 Key→新虚构 Key→保存 | same service；模型保留；按既有规则提示共享影响 | 取消共享确认/保存失败保留旧 Key 引用和配置 | 不删旧模型，不泄露旧 Key；新 Key staged 后 CAS 失败应清理新引用 | 待验 |
| F10 断开 | 已连接服务→断开→影响提示→确认 | 进入可连接；已有模型暂不可选；历史保留 | 取消没有写入，失败不能假断开 | 不删除 profiles/history/default 引用；不改其他服务 | 待验 |
| F11 重连 | F10 后重新 Key-only 保存 | 同一 service/profile 身份恢复，不新建一套重复模型 | 保存/目录失败语义同 F03/F05 | 不将后台旧结果灌回已断开/已改凭据的 scope | 待验 |
| C01 custom Responses | 添加自定义服务 | 默认 Responses；字段顺序与参考一致；Key 可选且掩码；等级/容量可达 | 名称/端点/model 验证失败保留其他字段 | 一次保存只落一个 service 和首 profile，未声明的能力不冒充已知 | 待验 |
| C02 custom Chat | C01 切 Chat，再切回 Responses | Chat 方言紧随协议；切协议清理不适用声明；界面无 env 新建/改绑 | 取消无写入 | 兼容既有 CBA 方言/声明，不能为视觉改变协议执行 | 待验 |
| C03 custom 编辑 | 编辑已有 service，保留凭据或换 Key | 展示端点→凭据的精简编辑；模型身份/数量保持 | 端点变动不能静默沿用旧地址凭据 | 新端点凭据显式选择，现有共享影响/CAS 不弱化 | 待验 |
| E01 旧 env 保留 | 隔离旧 env 配置打开/编辑非凭据字段 | 正常识别 env 来源；keep 可用；无改绑输入/选项 | 缺 env 明确不可用，不因 UI 去 env 而删配置 | 不读取/回显环境密钥；旧变量名不被清空或自动替换 | 待验 |
| X01 初始取消 | 固定/custom 草稿→取消/Escape/折叠 | 回原状态并恢复触发焦点 | pending 时关闭规则明确，无半写 | 配置版本、profile/service 数和凭据未改变 | 待验 |
| X02 保存失败 | 凭据存储拒绝或配置提交失败 | 安全可理解错误，输入可纠正/重试 | 不声称已保存、不发目录加载冒充成功 | 旧配置保留；新凭据事务回滚；错误不含 Key | 待验 |
| X03 CAS 冲突 | 打开 dirty 草稿后隔离配置被另一写者更新→保存 | 明确冲突、草稿保留；显式读新版本/核对/重试 | 不静默刷新 CAS 并盲覆写 | 不覆盖他人无关变更；目标已删除时不复活旧 service/profile | 待验 |
| X04 重复提交 | 保存/目录读取未返回时再次触发 | 仅一个有效操作或明确 busy | 不重复确认/重复写入/重复服务 | renderer、main、authority 所有权一致 | 待验 |
| X05 旧结果竞争 | 刷新中更换 Key/断开/外部版本变化 | 旧 scope/过期结果丢弃或明确冲突 | 不把旧目录成功显示为新连接成功 | 版本与服务/凭据 scope 均核对，不能仅比较 service ID | 待验 |

## 视觉对照矩阵与量化基线

必须实际渲染当前 Ariadne 参考源码，不能手写一个“类似参考”页面或沿用旧团队截图。截图只比较同一状态、同一主题、同一缩放、同一内容尺寸；记录 `innerWidth/innerHeight`、devicePixelRatio、zoom、模型面板 bounding box。Mac 原生标题栏不能混进 web 内容像素尺寸。若两个宿主侧栏占宽不同，须同时保存全窗与相同面板宽度的对照裁图，不用整窗同宽掩盖内容宽度不同。

推荐基础视口：1330×900、820×900，light/dark；另测紧凑 680×720 的 custom 对话框滚动。不是已执行记录。

| V ID | 同态截图内容 | 参考形态/需比对指标 | 基线差异或风险 | 状态 |
| --- | --- | --- | --- | --- |
| V01 | 未连接服务列表 | 已连接/空提示/可连接，卡片顺序、行高、动作位置、页末 custom 入口 | CBA 标题和 custom 按钮位置不同 | 待验 |
| V02 | OpenAI 展开连接 | 只有 Key 行；细分隔线；无名称/端点/协议/模型/env 输入 | CBA 当前是长“服务+首模型”表单 | 待验 |
| V03 | Key 已输入未保存 | password 掩码、按钮可用、focus ring 与校验状态 | 不能用“保存后另一窗口输入”冒充同态 | 待验 |
| V04 | 已连接且零模型 | 已连接服务行、没有伪造模型；模型页该组+空提示+动作 | CBA 基线零模型隐藏整组 | 待验 |
| V05 | 保存后目录失败 | 行内“Key 已保存/目录失败”及重试，与已连接分组并存 | CBA 基线无状态投影 | 待验 |
| V06 | 重试中/刷新成功 | 局部 pending、按钮状态、成功时间/无模型或模型列表 | 不能只拍失败与最终成功而跳过 loading | 待验 |
| V07 | 更换 Key/断开确认 | 同行操作、暖色断开动作、影响说明、确认按钮 | 不用通用长编辑表单代替 Key-only | 待验 |
| V08 | custom Responses 初开 | 名称→端点→协议→model→Key→等级→容量，560px modal 外框 | CBA 初始 Chat、顺序及折叠策略不同 | 待验 |
| V09 | custom Chat + 方言 | 协议/方言同一 grid；窄视口合理堆叠；body 滚动、footer 保持可达 | CBA 方言当前藏后段 details | 待验 |
| V10 | 校验/保存失败/CAS | 错误贴近表单；不遮蔽取消/保存；草稿保留 | 错误场景不能用全局 toast 截图替代表单本身 | 待验 |
| V11 | 新模型选择器 | 新模型出现、搜索、选择、失败保持、管理入口、焦点恢复 | 保留 CBA 作用域，不顺手照搬 Ariadne assistant-main | 待验 |

参考 `web/models.css` 的可核查数值：

- stack 16px；service list gap 7px（1、31–32 行）。
- service card padding 11px 14px，border 1px，radius 9px（35）；标题 14px（39）；操作 12px、padding 5px 8px（40）。
- badge 10px、padding 1px 5px、radius 5px、line-height 1.55（9）。
- 展开 detail max-width 520px、margin-top 10px、padding-top 9px、1px 分隔（43）。
- field font 12px、gap 6px、margin 15px 0；input padding 9px 10px、radius 7px（61–62）。
- custom modal max 560px，窗口两边各至少12px，max-height 100dvh−24px，radius13px；header/footer 12px 16px；body 独立滚动（49–58）。
- form grid 两列、gap14px，参考在 viewport≤600px 改一列（64、78）。CBA 基线按 container≤510px 折叠（`model-management.css:487–493`），同视口未必同列数。
- CBA 基线 card/detail/badge 的主要尺寸已相近；input padding8px/min-height35px、详情额外 bottom padding、字体 weight、custom body 顶部14px 与参考不同。应先消除状态和字段结构差异，再用实图判断这些细节，不凭 CSS 数字直接宣布视觉通过。

## 已执行检查

- 只读核对两仓 HEAD：与上列 CBA/Ariadne SHA 一致。
- 直接读取 reference 四个目标文件及必要 server/state 代码，独立追踪保存、后台发现、目录补模型和失败状态来源。
- 直接读取 CBA renderer、shared/preload、main handler、Rust desktop model_setup 与 ConfigStore；没有依赖旧证据文档的“通过”结论。
- 对 **git baseline blobs** 执行 9 项只读源码断言，确认 UI/model/protocol/savedProfileId 硬绑定、zero-model add gate、env GUI、参考 simple password 与 catalog failure/retry 分支都确实存在。9/9 只证明源码事实，不是运行测试。
- 未运行 Cargo/Electron/UI fixture；本文未产生任何“Mac 实包通过”的结论。

## 新版实包验收前需要的交接信息

- 精确包路径、构建提交/工作树 diff 指纹、内嵌 Rust sidecar 指纹；不能给旧包改名后作为新版。
- 可验证的隔离运行根、配置路径、缓存/日志路径与假凭据后端。不得读取/写入真实用户配置或系统 Keychain。
- 仅使用可公开的虚构 sentinel Key、隔离本机目录/生成 stub；记录哪些依赖被替身化。不能以 renderer `window.cba` 全量 mock 或替换打包 JS 的方式声称真实 UI→IPC→Rust 链路通过。
- 若 Keychain 或网络只能用 stub，此次最多证明相应依赖之前/之后的真实路径，不外推真实 Keychain 授权、真实厂商认证/目录或模型生成质量。
- 实包运行后将每条矩阵状态更新为“通过/失败/未测/受限”，附截图、具体动作序列及读回证据；来源不明确或不完整时维持未验收。

## Ariadne 源 UI 对照实测（非真实后端）

第二轮已完成参考侧的实际渲染和交互。隔离目录 `dot-tmp/cba-models-astra6/audit/reference` 保存 harness、32 张截图和 `artifacts/manifest.json`。harness 直接打包并挂载参考 HEAD 的 `SettingsPane`、`ModelSettingsPanel`、`ModelServices`、`ModelPicker`，复用原 `useModelSettings`、同源 API client、i18n、反馈组件和 CSS。相关 12 份源码文件的工作区 blob 与对应 Git HEAD blob 一致；参考仓保持 clean。未替换或重写源组件 JSX，也未启动 Ariadne 后端。Chrome 测试上下文通过 route fixture 仅模拟同源 HTTP 响应，外部 URL 拦截；不调用真实厂商、不接触真实 Key 或 Keychain。这个结果只建立**参考 UI 行为和视觉基线**。

- 运行环境：macOS Chrome headless 158.0.8127.37；1280×900、640×800 CSS px，均 DPR 1、visual viewport scale 1、zh-CN、light。参考 CSS 明确 `color-scheme: light`；CBA dark 如另测只算本地回归，不可冒充 dark 同态比对。
- 每次运行断言：固定 OpenAI 展开后恰好一个表单控件、`type=password`、空 Key 禁用保存；模拟保存失败保留 Key、409 保留草稿并用新版本显式重试；保存后连接与 zero profiles 并存；目录失败行、重试、空目录、模型页暂无模型；更换 Key 为空值；断开确认可撤回且不写；Custom 默认 Responses、字段顺序、Chat 方言、Escape/焦点返回；已有目录 profile 进入真实选择器，选择成功合上并回到触发按钮。
- 源端成功 UI 状态来自 stub 回执，不能据此证明 Ariadne 或 CBA 真实凭据存储/CAS/网络的有效性。未拿 renderer fixture 冒充 CBA 实包通过。
- 关键细节：初次 post-save 由原 state poll 可见“正在读取模型列表…”；Services 的错误行“重试”采用 `state.run`，写期间 poll 被抑制，因此该行原失败文案仍留着，重试按钮由外层 fieldset disabled；参考没有承诺将此按钮替换为 spinner/加载文案。两张图分别叫 `07-connected-catalog-error` 和 `08-retry-pending`，几何相同不是漏拍；Models 分组的手动目录刷新另有自己的 loading 状态。
- Key-only Controls：参考仅 Key、提交按钮；没有显式取消按钮，点击同一“连接/更换密钥”折叠。CBA 如保留独立取消，不应引入任何非 Key 字段。Custom 的 footer 是“检查草稿连接 / 取消 / 添加服务”，初始名称获得焦点。
- ARI-UI 结果文件：`<viewport>-01-unconnected`、`02-key-only-empty`、`03-key-only-masked`、`04-save-error-retains`、`05-cas-retains`、`06-connected-loading`、`07-connected-catalog-error`、`08-retry-pending`、`09-connected-zero-services`、`10-connected-zero-models`、`11-replace-key-only`、`12-disconnect-confirm`、`13-custom-responses`、`14-custom-chat-deepseek`、`15-picker`、`16-picker-selected`，扩展名均 `.png`。manifest SHA-256 为 `50696aaf8277ed47dc0399bb595088e61d13b77736ee82d68444718dd17f24c3`。

| Ariadne 实测项 | 1280×900 | 640×800 |
| --- | ---: | ---: |
| 模型面板内容宽 | 772 | 604 |
| 固定未连接行高 | 58 | 58 |
| OpenAI Key-only 展开行高 | 193.33 | 193.33 |
| 展开 detail 宽×高 | 520×125.33 | 520×125.33 |
| 掩码输入宽×高 | 520×38.59 | 520×38.59 |
| Key-only 提交按钮宽×高 | 78×34.14 | 78×34.14 |
| 已连接无附注行高 | 52.59 | 52.59 |
| 初次目录读取行高 | 76.19 | 76.19 |
| 目录错误/重试行高 | 86.19 | 86.19 |
| Custom modal 宽×高 | 560×728.34 | 560×728.34 |
| Custom body 高 / footer 高 | 619.81 / 59.14 | 619.81 / 59.14 |
| Custom Chat 协议/方言宽 | 各 256，两列 | 各 256，两列 |
| 模型选择器宽 | 320 | 320 |

注意 640 大于参考的 600px media query，虽然设置导航转为顶栏，但 Custom 的协议/方言和容量仍保持两列；后续若 CBA 在该视口变一列，应记录是容器布局差异，不应把参考图误读为一列。第二轮只完成参考侧，CBA 实包总表仍待验。

## 最终 Mac 实包独立快审

后续收口注：root 亲跑此包后要求删除目录失败的页顶重复提示，最终源码已仅保留行内并重跑 renderer 9组。用户随后要求直接本地编译，不再打包；因此下列图片仍是该修正前的包证据，不冒称最终源码截图。当前可复跑源码与边界见[交付入口](model-connection-astra6-delivery.md)。

**结论：本次快审未发现阻断交付的模型接入 UI 问题。** 已查看最终实包测试的七组截图（含两张分离的私有 Key 输入层）、实际尺寸与测试回执。下列结论只覆盖实际打包的 Mac renderer/main/private WebContents 加一次性副本内的确定性 sidecar fixture，不外推生产 macOS Keychain、真实厂商目录/模型、Windows 或用户验收。

- 实包测试文件：`dot-tmp/cba-models-astra6/packaged-evidence/manifest.json`，SHA-256 `e7ac5b649b9285907e623d947c4ff81d7336eae5e0453e299b4c5525ab4f2704`；脚本收据 `ok:true`、`realCredentials:false`、manifest `rendererErrors:[]`。源端与包均是 light / DPR 1，宽窗严格同为 1280×900。
- 窄窗实际为 **680×800**。已用同一真实源组件 harness 补跑相同视口（仅更换视口及输出目录），另存 16 张 `audit/reference/artifacts-680` 截图，manifest SHA-256 `6d89465f8af786a1294fe5275333f1ed4130187624f66796c9377831fe626a34`，上节 640×800 证据原样保留。严格同尺寸比对：参考 `680x800-11-replace-key-only.png` 对实包 07，Key 输入 x33、宽 520 相同；CBA 多出“尚未读取模型列表”附注，输入纵向下移。参考 `680x800-13-custom-responses.png` 对实包 06，弹窗均从 x60 开始、宽 560、容量两列且 footer 可达；CBA 弹窗约高 17px，不阻断。
- 主 WebContents 截图不含私有输入层。宽窗主图的 `sk-…` 是占位，不能当成实际明文；另张同态私有图实见掩码字符，manifest bounds 为 x319/y364/520×39，与主图槽位吻合。窄窗私有输入槽 x33/y436/520×39，初开更换密钥为空。证据是分层采集，不是单张桌面 compositor 截图。

| 截图/回执 | 独立审阅结论 | 仍有限制 |
| --- | --- | --- |
| 01 固定 OpenAI 展开 | 宽窗同尺寸时，服务行左右边与参考一致，Key 输入可见宽 520px，只有 Key 与保存，没有模型、协议、端点或 env 绑定字段。私有层虚构输入呈掩码 | 不证明真实 Keychain 保存或精确 focus ring 像素一致 |
| 02 连接/零模型 | 界面确认为已连接，原回执验证只保存 service 不造 profile；有明确的显式刷新入口 | Ariadne 保存后自动 discover；CBA 保留显式网络操作适配，不声称这一段自动发现同态 |
| 03 目录失败 | “已连接”分组留住；明确“密钥已保存 · 模型列表读取失败”+重试，语义与参考相符。CBA 额外显示顶栏反馈，差异不阻断 | 目录失败是 fixture 结果，不是厂商故障实测 |
| 04 目录恢复 | 独立图证确认 OpenAI 分组、有效模型及可见性控件；测试回执确认不重新输入 Key 即可重试并加入返回模型 | 截图没有证明选中模型后真实发起生成，亦不能代替完整手工添加或会话选择回归 |
| 05、06 Custom | 宽、窄均可见名称→API 端点→协议（默认 Responses）→模型 ID→Key→思考等级→容量，footer 的检查/取消/添加完整可达；结构与参考近似。Key 在合法端点前不可填，是宿主凭据作用域适配 | 此包截图为 Responses 初开，Chat 方言分支、真实 Custom 保存/失败/CAS 不由这组截图证明 |
| 07 窄窗固定换 Key | 紧凑布局没有遮住或截断 Key、连接动作；私有层对位，没有回填旧 Key | 仅已连接的更换 Key 状态，非全窄窗状态穷举 |

上一节行为矩阵的“待验”保留为原计划状态；本节只将有最终包证据的固定 Key-only/掩码、零模型连接、目录失败和重试、Custom 基本结构与窄窗标为已核验。原矩阵中未由本节明确覆盖的运行项（如 CAS 并发、断开确认实际写入、旧 env 执行、全部选择作用域）不以快审代替正式验证。
