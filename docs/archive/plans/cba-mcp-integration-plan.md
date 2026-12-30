# CBA 通用 MCP：渐进式接入

本文保留原接入顺序和后续声明方案。已交付范围与端点边界见 [MCP 能力](../../../capabilities/mcp-client.md)，实际待验收项见 [STATUS](../../STATUS.md)。文中原分支及验收安排用于追溯当时的实施阶段。

目标：用户登记受信任的 MCP 服务，CBA 在正常会话中发现、筛选、请求审批并调用其工具，结果像已有工具一样回到会话；CLI/TUI/桌面共享一个实际配置。桌面用已认可的设置壳，MCP 页的布局以真实可见 Codex 为参照。Ariadne 参考实现分层与失效测试，不复制其 TypeScript/SQLite、项目调度或设置 UI。

基线 `1db0a9a`：现有 `rmcp 3.8.0` 仅支持固定匿名 Parallel 网页检索路径（`src/web/parallel.rs`），不当作通用目录，也不动它的权限、缓存或用户接口。保留 `ConfigStore`、Rust 会话装配、监督 Worker、审批 broker 及持久 Call→Output；桌面 app-server stdio 是 CBA 私有协议，不是 MCP 传输。[关联既有延期边界](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#mcp阶段联动评估)。

## 必须保住的边界

- 只从用户明确登记的配置取服务；未配置、停用或未允许的工具不因模型文本、项目文件或服务声明而上线。管理页读取不启动/连接；显式诊断只握手和发现，不发执行调用，不借给业务会话。设置写入走原配置版本保护；秘密不进普通配置正文、IPC 显示、工具声明及诊断。
- 服务 ID、原工具 ID 和稳定模型别名分离。目录、Schema、输出与期限有界；采样时固定定义，已有模型应答不改绑成新 handler。新调用仍经服务、工具、网络及审批复核，服务自报只读不放行。未知、撤销或失效失败，不扩大已有文件/执行权限，不将外部服务冒充受本地沙箱保证。
- 传输错误、工具业务失败、取消、真实效果未知分别处理。没有可靠结果不声称未执行也不重放写调用。用户结束会话释放实际连接和进程；项目、会话、工具允许与审批分开。旧会话重读不重启工具，旧普通配置无需迁移。
- 用户不选具体服务时，验收用隔离本机测试服务、假模型和假认证；运行第三方未经授权的进程或联网、访问日常历史/密钥、改系统权限都不属于验收。

## 可独立交付的批次

| 波次 | 交付与通过线 | 不抢做 |
| --- | --- | --- |
| W1 · HTTP 真实闭环 | 用户配置 → Streamable HTTP 初始化及有界工具目录 → 工具白名单与单会话绑定 → 实际模型请求 → 有对象的当前审批 → 原 Worker 调用 → 真实 Call/Output 与模型二次消费。两个独立审批允许/拒绝、拒绝零调用、停用和网络拒绝不探测、失败/取消/断线不重放、退出回收真实可见。用和 GUI 相同的 Rust app-server 入口验证，禁在验证环境里放真实凭据。 | 不做项目层自动配置、STDIO、OAuth、附带工具安装、GUI 空页或会话间继承。 |
| W2 · 受管 STDIO 与共享管理 | 正式 `mcp` CLI、TUI 可查看共享服务和实际状态；注册／启停／删除及独立显式检查走 Rust 配置事务。STDIO 用明确命令和参数、限定环境/工作目录和宿主启动准入，不拼 shell、无沙箱失败后的不受限兜底；按平台证明进程及后代回收。只显示已证状态、分开「已配置／启用／可用／需授权／不可用」。 | 不为 MCP 改造普通命令 PTY、添加全局 shell 或引入自动找/装服务。 |
| W3 · 桌面真正可用 | 在真实 Mac 开发版走「添加 → 保存 → 显式检查 → 用原审批允许工具 → 看到原会话结果」，同时测暂停/恢复、失败与配置并发。按 Codex 模式用右上添加、居中分组列表、行尾开关/齿轮和详情，保存和执行连接分开；对照亮暗与宽窄，保键盘焦点。真实存在内置服务才有内置组，分别展示本地状态，不造按钮。 | 不复制 Codex 插件/推荐目录、账户或 Ariadne 的设置 UI。 |
| W4 · 授权与扩展内容 | 前三波稳定后做普通 OAuth 显式认证/退出及受保护凭据；仅对声明能力的服务开放资源与有界图片。验作用域、迟到回调、取消/刷新、错误回收、断线不重放、无敏感值及类型化图片的实际模型请求；区分 wire 能发送与模型真能看。 | 不做内置 Playwright、浏览器/依赖下载、插件市场、OpenAI 登录、云连接、任务系统或自动执行。 |

参考：[Ariadne 现有契约，固定主线 2491c30](https://github.com/xczl-785/Ariadne/blob/2491c306d977522eff9d6cefaa53e1fbfb5916d1/docs/contracts/mcp-integration.md) · [Codex 官方桌面流程](https://learn.chatgpt.com/docs/extend/mcp#configure-in-the-chatgpt-desktop-app) · [11 月 27 日发布方的 Codex 26.1120 MCP 多步实拍](https://brontir.com/setup/codex#codex-mcp-setup-screen-by-screen) · [STDIO 表单](https://qontex.nl/toevoegen/chatgpt-desktop-add-mcp.png) · [HTTP 表单](https://qontex.nl/toevoegen/chatgpt-desktop-add-mcp-http.png)。公开实拍只对其版号和展示场景负责，不冒充本机当前实测。

每批在 `feature/cba-mcp` 以可复验增量推送，Mac 原验收副本只可安全快进，不替用户启动或关闭应用，不合主；跨阶段只为碰到实质安全/数据或行为矛盾重开讨论。实施状态归 [STATUS](../../STATUS.md)，已实测事实归能力与证据，不把计划写成已经支持。

## W4 的交付分界

后续批仍由同一 feature 和接入状态承担；以下是验收边界，不代表已经实现。

| 切片 | 最短真闭环 | 失败与保留的边界 |
| --- | --- | --- |
| W4a · HTTP OAuth | 显式认证已保存的 HTTP 服务；严格发现资源及发行者，分别验证公开预注册和动态公开注册；实际本地浏览器回调与 PKCE，授权通过后保存为此服务的受保护本机记录。新会话重新发现、原审批后单次调用。CLI/桌面只是两个入口，不另养账号真相源。 | 路径、发行者、受众、范围和尝试版本不一致则拒绝，取消/超时/注销不允许迟到结果重建授权。轮换刷新不明需重新授权，断线/拒绝/401/403 不重发工具。未部署正式 CBA client metadata 文档前不声称 CIMD；暂不复制 Codex 专属登录、供应商兼容特例或凭据明文回退。 |
| W4b · Resources | 服务声明 Resources＋用户独立允许；由同一 MCP 连接列出，读取绑定到真实列表结果和具体服务，仍独立走人工审批，能安全承载资源独立服务。 | 不将任意 URI 或服务链接当作 HTTP 请求、本机路径、订阅或可执行命令；范围变更、断线、取消后不能用旧目录继续。分页/正文有硬上限，不做自动资源注入。 |
| W4c · 真实图片结果 | 紧凑、有界的 PNG 真解码；已授权工具或资源返回的类型化图像进入支持的 Responses 工具结果，原 call ID 不变。Chat Completions 和未证的视觉模型只取文字与图片省略说明。 | 不把 Base64 装成工具文本或伪造一条用户消息；原始图只在获准的现有运行范围内，不落日常诊断和旧会话历史，恢复只看摘要、不自动重取。不做厂商声称的视觉能力自动推断。 |

验收分别看代码/单测、可控的实际网络/回环回调、原生入口、模型协议与有真实样本时的模型视觉效果。合成凭据/假浏览器/假钥匙串及单平台结果必须如此标注。协议依据：[MCP 2025-11-25 OAuth](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization) · [原生回环](https://www.rfc-editor.org/rfc/rfc8252#section-7.3) · [发行者回调绑定](https://www.rfc-editor.org/rfc/rfc9207#section-2.4) · [Responses 工具结果类型](https://developers.openai.com/api/reference/resources/responses/methods/create)。


## 同一会话热加载

用户保存并启用 MCP 服务后，可以留在原对话继续发送。下一普通回合首次采样前，宿主采用新配置并通过 World State 追加工具目录变更。已有请求前缀得以保留。保存发生在运行中时，桌面提示下一轮生效。

### Codex 对齐依据

本地 Codex `013972416` 将运行时刷新和模型声明投影接在一起。设置重载标记运行时待刷新，采样前采用新绑定。启用 `IncrementalTools` 且模型使用 Responses Lite 时，`top_level_tools` World State 分区比较实际工具定义的稳定哈希，初次追加完整声明，随后用 `additional_tools` 追加新增和改动的声明，用单独通知表达移除。不变时不发更新。它依据历史中的声明决定既有上下文窗口的模式，并在新窗口重建基线。启用增量时，采样请求不再通过顶层 `tools` 重复发送目录。该固定版本的 `IncrementalTools` 默认关闭，普通 Responses 仍从顶层 `tools` 发送声明。

源码入口为 `app-server/src/mcp_refresh.rs`、`core/src/session/mcp.rs`、`core/src/session/step_context.rs`、`core/src/session/world_state.rs`、`core/src/context/world_state/top_level_tools.rs` 和 `core/src/session/turn.rs`。Deferred Tool World State 是另一条发现提示路径。它描述可搜索的工具命名空间，工具搜索结果另携带实际声明。CBA 本次对齐前者的增量声明语义，公开 Responses 的 [`additional_tools` 与缓存规则](https://developers.openai.com/api/docs/guides/prompt-caching#manage-tools-with-append-only-updates)用于验证实际适配器，内部 Responses Lite 能力不作为外部服务能力的证明。

### CBA 发布与投影

- Rust 宿主按会话绑定的来源读取 MCP 配置，通过 MCP 片段等值判断跳过未变项。刷新继续使用原会话的有效权限、工作区和审批 broker。以根会话为单位采用同一份已验证配置，起初没有 MCP 的存活会话也能接入。
- 切换时先撤回受影响的可调用绑定，再收尾旧连接并限时发现新目录。旧工具定义、资源引用和对应待启动授权不能指向新连接。启动、清理或发现失败只影响 MCP，普通对话仍可继续。Windows STDIO 的 Job 回收无法确认时，明确报告，并禁止为同一个受管目标启动第二棵进程树。网络权限撤回时不得为清理发出新网络请求。
- 发布前复核配置版本及会话、权限和取消状态。迟到结果无法覆盖新配置。禁用、删除服务和收窄白名单在同一回合边界生效。已发调用的结果仍归原 Call，超时或断线后禁止自动重放。
- World State 负责模型可见的工具目录，按照稳定工具身份和实际声明内容比较，追加新增与变更声明以及移除通知。连接、进程、已编译 schema 和执行绑定由 MCP 运行时持有。模型投影消费已采纳快照，历史声明不产生调用资格。撤回自采纳新快照起由执行层生效。同名 schema 更新使用新参数校验，已有调用继续关联其原快照。
- 增量窗口保留既有系统指令、历史、调用结果和声明顺序，只追加变化。重复读配置、发现结果重排、连接恢复后声明相同均不产生更新。恢复与压缩沿用 World State 的已接纳基线及重建规则，重试复用冻结请求。旧窗口保留原有序顶层工具基线，支持增量的适配器从该基线追加变化。
- 一律刷新根会话运行时。对支持 `additional_tools` 的端点验证投影、调用与缓存。缺少追加能力的适配器保留当前模型窗口的声明前缀，改动过的旧工具由宿主拒绝，更新后的声明在新窗口生效。

### 渐进实施与验收

#### 试用反馈后的推进顺序

1. 对照 Codex 的默认 MCP 调用策略。Ask 将需要审批的调用交给用户，Auto 使用现有审核器，Full Access 在原许可和执行约束内放行普通工具调用。工具级提示识别明确只读、破坏性及开放世界操作。保留已有 MCP 资源的独立批准规则。先覆盖三个档位、连接身份、停用和权限切档回归。
2. 拆开运行时刷新与模型声明。给旧窗口保留有序的顶层工具基线，运行时下一轮按最新绑定刷新。兼容 Responses 在原历史末尾追加变化。能恢复或在刷新前捕获的基线应在重新打开时复用。旧版本从未保存原始工具表，首个升级回合无法承诺重建所有旧请求字节。
3. 按端点验证可追加的声明方式。普通 OpenAI API `gpt-6.1-sol` 已用固定顶层 `tools` 实测，新增声明可调用，返回结果可消费，由 `additional_tools` 引入的工具可用同名方式更新 schema。原生替换顶层 `tools` 中的定义仍待验证。基线请求 1,859 输入 token，追加请求 2,009 输入中命中 1,856，其后结果请求 2,061 输入中命中 2,006。其他协议仍按各自能力验证，运行时刷新不依赖这些结果，也不为新工具自动重写已有请求前缀。

#### 0 · 验证模型协议

先分别核对 CBA 的 ChatGPT 额度接入与 OpenAI Responses 请求。固定测试输入，发出初始工具声明，追加一个带参数的工具定义，确认模型返回对应调用、CBA 可以回送结果，以及后续同名定义更新时采用新参数形状。用模拟端点证明请求结构和 Call/Output 因果。用户已确定由其稍后在真实端点试用，验收记录区分公开协议支持、离线验证和实际账号结果。

协议核对确认 CBA 的 ChatGPT 额度接入（SIWC）和普通 OpenAI API 都使用公开的 Responses HTTP 端点，认证方式不同。SIWC 公开支持 `additional_tools`，要求流式、`store: false` 及完整有序 `input`，并且不支持 Responses `tool_search`。Codex 自有 Responses Lite 请求头和功能开关只作为行为参考。有限的 HTTP/SSE 样本、调用参数和旧前缀可使用 [`responses_incremental_tools_check`](../../../examples/responses_incremental_tools_check.rs) 复现。回环测试使用假认证，覆盖普通函数和 CBA SIWC 的 `functions` 命名空间两种请求结构。在线模式显式选择 `--api <model>` 或 `--siwc <账号保护目录> <model>`，模型应来自对应账号的可用目录。探针只发合成对话并返回固定工具结果。[SIWC 预览限制](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations) · [Responses 请求定义](https://developers.openai.com/api/reference/resources/responses/methods/create)

#### 1 · World State 增量工具声明

在现有 World State 快照内增加工具目录分区，沿用 Agent 的容量检查、持久接纳和重试边界。新增量窗口写入初始声明，后续在 `input` 的原有历史之后追加有变化的定义和撤回通知。模型适配器按已验证的协议输出声明，顶层不再重复发送动态目录。增量窗口的身份随历史恢复。正常压缩在新窗口单次重建工具基线，并继续保护紧随其后的待采样输入。

验收覆盖首次声明、无变化、重排、追加、同名 schema 变更、移除、重复采样、保存失败、恢复和压缩。以连续的实际序列化请求断言旧 `input` 项、顶层稳定字段和请求中适用的缓存身份一致。假模型导出的请求用于确定性验证。服务端实测单独记录 `cached_tokens` 与总输入 tokens，比较暖缓存时无变化、追加后的首轮和新增目录稳定后的后续轮。本切片可用受控工具快照交付，先稳定投影和恢复行为。

#### 2 · 同一会话接入 MCP 刷新

在普通回合首次采样前读取配置修订并串行刷新。MCP 运行时发布同一份目录及执行绑定，World State 据此追加声明。发布前复查配置修订和权限。取消、失败或更晚的保存使旧候选无法发布。受影响旧绑定先撤回，旧连接和未完成的调用按原运行时规则收尾，普通对话仍可继续。提交本切片时一并覆盖迟到发布、失效审批及 Windows 回收失败等会影响正确性的路径。

验收使用原生 Windows STDIO 与合成 HTTP。在同一增量窗口先完成普通对话，再保存并启用 Agent Board。原对话下一轮追加 `get_board`，首次审批后只调用一次，模型收到原调用结果。同一配置重复保存不重复声明、不重启服务。禁用、删除或收窄工具列表后，下一轮追加撤回并拒绝旧调用。运行中保存只在下一轮采用，原回合的 Call/Output 连续性可复验。

#### 3 · GUI/TUI 状态与组合回归

复用现有设置、管理页和会话事件，区分配置已保存、会话下一轮待采用、连接中、可用及失败。界面从运行时发布结果展示会话实际状态。独立检查仍只探测其显式选中的目标。覆盖两次连续保存、多会话独立状态、连接失败再保存、配置错误和取消。最后在桌面和 TUI 各走一次同会话启用与撤回，记录运行时结果和模型缓存实测分别覆盖到哪些端点。

连接预热、未变连接复用及回合内 Step 刷新放在上述闭环后评估。引入时以多服务启动耗时或长回合实际需求为依据，沿用同一发布和声明接纳机制。

现行 CBA 行为见[能力说明](../../../capabilities/mcp-client.md)。

## 旧会话和多协议的后续计划

用户在 TUI 或桌面保存并启用 MCP 后，可以在原对话的下一普通回合使用新工具。旧 Call 和 Output 按原顺序回放，新调用按当前目录、配置及会话权限准入。能保留的模型请求前缀继续复用。现有接入与试用记录见 [MCP-009](../../../capabilities/mcp-client.md#mcp-009-根会话在下一轮刷新)。

沿用三处职责。MCP 运行时拥有连接、当前工具目录和执行绑定。World State 接纳并保存模型可见的目录变更，沿用历史、重试和压缩边界。模型适配层依据实际协议、端点和模型能力选择声明格式。持久的历史声明可供回放，当前调用资格由执行层复核。

### 第一阶段 · 旧会话兼容

- 沿用已有的运行时刷新，先补齐旧 Thread 的续接。可恢复或在下一轮刷新前可捕获的有序顶层工具表继续作为该模型窗口的基线。升级前从未保存且无法恢复时，按当前允许的目录建立首个可证基线，保留历史消息和原有 Call/Output。该次请求的旧缓存前缀视为未知，后续按已接纳的基线稳定回放。
- 验收覆盖升级前没有 MCP 状态的旧记录、已持久化工具基线的记录，以及持续打开的旧窗口。桌面和 TUI 共用 Rust 路径，完成原 Thread 启用、调用、撤回和再打开。重复保存不重复声明，撤回的旧调用由宿主拒绝，刷新失败时原对话仍可继续。涉及模型路由切换或压缩时，验证历史因果与现有模型窗口边界。

### 第二阶段 · 原生协议能力与缓存

- 将现有特例收敛到模型适配层的能力判断，分别判定原生新增、同名替换和撤回。按实际协议、端点和模型选取证据。先覆盖已知的普通 OpenAI Responses 和 SIWC 路径。Custom Responses、网关和其他模型按各自证据采用，未知组合走下一阶段的兼容路径。
- 固定旧前缀，分别验证三类序列：新增工具并消费结果、同名更新由 `additional_tools` 引入的工具、同名更新来自旧顶层 `tools` 的工具。撤回同时验证宿主立即失效与模型收到更新通知。若旧顶层定义无法原地替换，该窗口由宿主拒绝旧定义，在兼容入口或下一自然建立的窗口采用新定义。新 Responses 窗口是否统一使用首条 `additional_tools` 声明，按同名替换的协议证据确定。
- 离线比较连续请求中共同前缀的实际序列化结果，覆盖重复采样、恢复和压缩。在线验证分别记录每种已测端点的 `cached_tokens` 和输入总量，比对暖缓存、一次变更及稳定后的后续轮。把请求前缀稳定和服务端是否命中分别记录。

### 第三阶段 · 缺少原生追加能力时的通用入口

- 先选一个 CBA 已接入的 Chat Completions 路由完成闭环。保留稳定的模型工具入口，通过 World State 追加 MCP 目录变更。入口解析真实工具身份和参数，复用当前 MCP 注册表、审批与 Worker，工具结果按原 Call 回传。此阶段采用结构化工具调用，范围限定为 MCP。
- 新窗口预置入口，即使暂时没有 MCP 工具也能在后续回合接入。旧窗口若已声明入口，则直接使用目录变更。若协议不支持追加且旧窗口无入口，继续保留历史，在下一自然建立的模型窗口放入入口。旧窗口里工具目录变更带来的可用性限制需要明确呈现。
- 验收用同一旧 Thread 走启用、目录变更、调用、拒绝和撤回，检验入口已经存在时请求开头的工具声明保持稳定。第一、第二阶段完成后集中复核一次，兼容入口单独验收。

参考 OpenCode 主线的[协议变更规划](https://github.com/anomalyco/opencode/blob/8b3bb7dda472f62f0d5f5feca9db6d4799eca669/packages/ai/src/tool-updates.ts#L45)、[Responses 声明格式](https://github.com/anomalyco/opencode/blob/8b3bb7dda472f62f0d5f5feca9db6d4799eca669/packages/ai/src/protocols/openai-responses.ts#L177)和[会话目录更新](https://github.com/anomalyco/opencode/blob/8b3bb7dda472f62f0d5f5feca9db6d4799eca669/packages/core/src/codemode/instructions.ts#L40)。原生 [Anthropic Messages 已列为延期](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#原生-anthropic-messages-与-mcp-增量声明)。
