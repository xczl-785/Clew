# model-services

## Quick Read

- **id**: `model-services`
- **name**: 可配置模型服务
- **summary**: 从单一应用配置管理SDK专项及自定义模型与独立凭据，Provider配置与模型选择独立，支持Custom草稿测试和同会话切换。
- **scope**: 自定义Chat/Responses、OpenAI API SDK、ChatGPT账号(SIWC)、DeepSeek SDK、MiMo API SDK、MiMo Token Plan SDK、OpenCode Go、Kimi标准API、GLM标准API、MiniMax标准API、独立认证、版本提交恢复、托管TUI管理修复、运行快照与失败恢复、独立验证。
- **entry_points**: `/models`、`/configure`、`--config`、`config path/restore`、`--profile`、`AppConfig::resolve_model`；[桌面「设置 → 模型与接入」](desktop-local.md#设置与模型)
- **shared_with**: `agent-runtime`、`tui-conversation`、`model-protocols`、`desktop-local`
- **verification**: state/cache拆分已跑Windows库、主程序及配置/日志CLI回归；具名证据见MS-009链接。历史真实服务范围见文末，不扩大为其他平台认证保存已支持。

接入管理、配置事务与身份由本页维护；完整响应、流式协议及状态续接见 [model-protocols](model-protocols.md)。MS编号跨两页保持唯一；本页用量观测为MS-019，协议页MS-017为Chat可空工具增量。产品提示随[界面语言](internationalization.md)切换，下文中文提示含义不限定当前语言。

## Current Rules

### Anthropic API SDK 与 Custom Anthropic Messages

桌面「设置 → 模型与接入 → 服务」创建 **Anthropic API SDK**，填写官方 Anthropic API Key；连接固定官方 API，刷新目录后到模型选择器挑模型。已有兼容中转站则创建 **Custom**，填写该接入的 API 根地址和本身的凭据／显式无认证，协议选 **Anthropic Messages**，可以直接填发布者模型 ID。TUI 用 /configure 接入、/models 选择。保存不隐式选择模型或发送生成请求；失败可在原服务修复凭据并重读目录。

思考档按当前接入目录真实提供的模式与档位，缺少证据时保留服务默认。官方工具回图要求目标模型的目录明示支持读图；Custom 有默认关闭的独立“允许工具回图”，不由用户传图开关自动授权。两个入口与其凭据／模型选择独立，支持同一会话切换和子 Agent 选模型；不兼容的旧协议私有状态不会被重放。功能用合成凭据和回环环境验证，真实 Anthropic 账号与 Windows 终端/GUI 尚未验证。详见[原生 Messages 契约](../docs/contracts/MODEL_PROTOCOL_CONTRACT.md#anthropic-原生-messages)。


### MS-001: 启动配置决定服务和模型

DeepSeek固定接入已支持精确Flash/Pro的Responses：新建官方目录profile自动采用Responses，旧Chat不迁移；支持关闭/服务默认/low/high/max及明文思考、工具状态保存回放。技术验证使用本地HTTP/SSE与状态夹具，真实服务体验仍待验证。MiMo API与Token Plan的三款已核实v2.6文本模型也支持Responses及关闭/默认/开启，产品回放身份隔离；旧Chat保持可用。

`/configure`可选择OpenCode Go并保存独立API key，后台获取Go真实目录；新profile为Responses/ServiceDefault。生成自动携带本Thread稳定session及CBA UA，目录和生成走不同gateway路径；主方、子方、压缩、审批和自动标题已接入同一身份传递规则。真实订阅权限、区域及网关翻译效果仍需用户体验。

`/configure`也提供Kimi国际、GLM国内、MiniMax国内标准API入口。新profile默认服务思考策略，按精确模型限制关闭与effort；GLM列表明确展示官方参考来源，Kimi/MiniMax走正式目录。工具、明文思考或Responses summary均完整保存和回放；真实端点体验尚待验证，百炼未接入。

Gemini Developer API（Key）与 Google Vertex AI（标准 ADC、项目及位置，或 Cloud Console 绑定服务账号的 API Key）是两个独立接入，共享原生无状态文本／工具路线。Vertex ADC 通过官方 `publishers/google/models` 动态拉取当前区域的生成式 `gemini-*` 模型（跨页去重 `@<digits>` 版本别名，不再由内置静态列表截断）；Vertex API Key 无 Google 侧列模型接口，改为无密钥在线拉取 `https://models.dev/api.json` 的 `google-vertex` 公开目录（`gzip` 压缩，自动过滤 `deprecated` 与非文本/合作方模型）。桌面与 TUI 均支持保存后自动刷新、打开模型管理/选择器时 24h TTL 后台静默刷新及手动刷新；保存不运行生成探测、不替换默认；使用及实测边界。

**Evidence**:
- 实现：`src/model_catalog/vertex_catalog.rs` — `fetch`、`fetch_models_dev_vertex`、`parse_models_dev_vertex`；`src/desktop_data/model_setup.rs` — `snapshot`。
- 测试：`src/model_catalog/vertex_catalog.rs` — `vertex_key_catalog_fetches_models_dev_gzip_filters_non_gemini_and_deprecated`、`vertex_oauth_publisher_catalog_paginates_filters_and_keeps_no_partial_error_snapshot`。

服务接入类型、profile、默认选择及配置时机遵循[模型服务契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md)。SDK与自定义在同一列表管理，不按模型名推断；MiMo API与Token Plan有独立类型、默认端点和认证。新Thread创建前验证选择与认证，托管空白页不要求预先提供未使用服务的key；压缩跟随当前profile与backend。

证据：配置与启动。

### MS-003: 托管TUI空闲切换模型

通过`/models`、`/model`本地选择profile；切换及更新语义遵循模型服务契约。日常选择按用户接入名称分组并搜索，模型/思考后Enter直接回原对话，Esc保持旧选择；偏好只在root选择成功后记忆并跨重启恢复，不改启动默认或文件原reasoning。

后台刷新仅更新管理展示；主/子Agent执行新Turn前读当前配置与真实认证值，同ID新设置自动采用，当前Turn保持快照。缺认证、删除或坏配置阻止新轮，不沿用旧快照。

显式模型选择由运行owner重建同Thread的新Session，失败按原冻结快照回退；双重失败保留Thread身份。按轮自动刷新失败不走旧模型回退。

整个Turn共享一次解析的配置与认证；原工具执行域、草稿及历史阅读继续保留。

证据：模型切换与回退。

历史不兼容原因经`ModelErrorReason`、`SessionPreparationError`、`ModelSelectionError`传至选择器，区分候选失败后恢复成功和双重失败；未分类错误保守展示，恢复失败不宣称原模型可用。用户已验收错误反馈；`native_history_projection_admission_keeps_durable_facts`、`selection_feedback_renders_reasons_and_actual_recovery_outcome`有既有离线回归证据。历史投影及验证边界见收束记录。

### MS-004: 单一配置提交与独立凭据基础

默认用户级来源不随cwd/--repo变化，`--config`选择单文件。可编辑文档区分显示名与稳定标识，缺凭据仍是结构有效配置。配置owner提供版本检查、跨实例锁、保留无关设置、有效备份与坏文件恢复；绑定仓库写入在创建辅助文件前拒绝。新密钥先取得新引用，配置失败只清理新引用；Windows 使用系统 Credential Manager；macOS 的 API key 使用系统用户 Keychain，同用 CredentialStore 引用契约，不自动放开二进制访问。Linux 仍仅能用已有环境认证或不认证，没有明文兜底。

**Evidence**:
- 实现：`src/credentials.rs` — `CredentialStore`；`src/desktop_data/model_setup.rs`。
- 配置事务与凭据；桌面密钥隔离实测与未验证范围。

### MS-005: 托管模型管理与修复

`/models`与`/model`进入同一工作选择器，Provider配置与选择分离，不通过F2/F3互相跳转或打开旧向导；当前选择与文件默认分离，共享服务密钥也纳入影响确认。Provider表单版本冲突保留草稿，明确重载可重放修改字段并采用最新未改字段；本机密钥遮蔽、不回填。

首次无默认不隐式云端回退；坏JSON和读取错误仍可进入独立文件修复子页，未知内容不允许盲覆盖，返回保持Provider草稿。

首次提问缺凭据保留未发送草稿且不创建Thread。旧高级表单、裸管理列表和专属命令退役，文件中的高级设置继续有效。

证据：管理修复与草稿。

模型/思考选择与接入配置采用共享模态弹窗布局，原对话背景保留并弱化；页面尺寸适配宽、窄、短终端，背景输入光标隐藏。只调整呈现，既有管理按键、业务命令及选择/保存语义保持。

证据：管理弹窗呈现。

工作模型弹窗的搜索框显示原生编辑光标，键入和粘贴即时过滤，中文长输入保持光标可见；模型与思考列表支持视口滚轮、悬停反馈及左键沿Enter路径选择。鼠标行映射取自真实绘制区域与ListState offset，分组标题不可选，单行视口可跨分组滚动。

证据：搜索、鼠标与终端光标。

模型搜索字段回归：`search_matches_model_and_connection_names_without_protocol_details` 验证仅模型/接入显示名称参与匹配，协议字段不导致误匹配，大小写、清空及可见性规则保持。

`/configure` 提供 OpenAI API SDK 的密钥表单，普通 API 认证与订阅登录分开；目录补缺 profile 采用 Responses/ServiceDefault，不换默认或当前模型。OpenAI模型可选有证据的effort，普通API已接通Native思考状态保存与回放；精确官网资料、旧预算保护及认证/端点缓存作用域沿既有规则。未知能力保留原策略并标未确认，不静默关闭。

证据：OpenAI API SDK 接入。

### MS-006: Custom草稿连接验证

验证作用域、期限、取消与结果有效性遵循[模型服务契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md)。管理owner记录带revision的Custom草稿连接结果；旧已保存profile的问答/工具测试任务及结果投影退役。测试不改变当前模型、默认或研究Thread。新key在草稿探针中只存在内存，认证准备仅冻结一次。工具调用的协议能力仍由正式请求与wire测试覆盖。

证据：Custom 草稿验证。

### MS-008: Provider配置与后台目录补全

`/configure`独立打开SDK/Custom分类的Provider入口，已配置项末尾绿色勾选。SDK可输入API key与可选显示名，可添加同类型的独立接入。Custom精简表单可选填首个模型，模型有显式协议及容量；空容量采用256k/4k初始预算。Custom既有名称只读；已保存接入的编辑页可查询目录并打开候选的新模型草稿，不自动保存或选择该模型。Custom协议项显示本地化的`OpenAI Chat Completions`与`OpenAI Responses`，保存值仍为`chat_completions`/`responses`。

Custom Responses与OpenAI Responses一样默认在请求体发送根ThreadId的`prompt_cache_key`；服务拒绝时按普通请求错误呈现，未提供关闭开关。Chat路径不发送该字段。

后台目录补齐按真实模型ID与元数据添加缺失SDK profile，并同步已有profile明确标为auto的预算字段；manual字段、默认或可见性保持；无模型的SDK可在`/models`按F5显式重试。

模型管理视图按服务解析可用性和目录认证作用域，同次构建复用结果；模型能力直接从已接受的profile和目录资料派生，不逐模型重新序列化/解析完整配置。复用仅限单次视图，不跨刷新缓存密钥。SIWC周期账号列举在资料不变时不触发全局视图重建，也不显示后台加载跳变；显式刷新和真实状态/用量提示变化仍更新界面。离线回归覆盖5/140/500模型的每服务凭据读取次数及账号不变/变更/失败路径。

旧高级目录/参数向导移除，其余高级参数通过配置文件设置。Desktop 的 Custom 新建模型表单及模型编辑表单提供「图片输入」选择器；非账号型 SDK 模型也可进入编辑，三态覆写及默认兼容规则见[模型服务契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md#配置和选择)。默认值不冒充服务实际容量。

证据：`src/desktop_data/model_setup.rs` — `image_input_reads_saves_and_defaults_for_legacy_drafts`、`image_input_sdk_override_preserves_service_and_model_settings`、`image_input_legacy_config_reads_as_auto_and_invalid_policy_is_rejected`；`desktop/test/model-settings.test.mjs` — `image input policies survive draft validation and the settings bridge`；`desktop/src/renderer/ModelManagement.tsx` — `CustomServiceDialog`、`ModelProfileDialog`。

证据：Provider 保存与目录补缺。

### MS-009: 跨重启模型接入记忆

最后成功工作模型、思考选择与随机盐保存到`<配置文件>.model-state.json`，接入目录另存`<配置文件>.model-cache.json`；缓存删除或损坏不影响持久选择与偏好，旧`model-memory.json`不读取或转换。托管启动explicit→default→有效last，既有思考恢复规则不变。目录含真实rich/id-only资料，作用域包括配置来源、端点/backend和认证指纹；偏好另含稳定profile/service身份、模型ID/协议/声明及文件原reasoning。

不同配置来源、凭据轮换、身份或策略变更不沿用旧资料，显示改名保持同一身份。

取消/失败不提交，损坏与写失败不破坏有效配置或模型；验证结果仍进程内。

证据：接入记忆与作用域。

证据：启动选择优先级。

### MS-010: 接入操作的安全错误提示

SDK、Custom Chat/Responses保留有界HTTP状态或稳定网络类别，经Agent到实时TurnError；正式TUI、Custom草稿及目录按操作统一生成安全本地化提示。只有精确官方SDK端点获得厂商细分语义：402余额、MiMo401密钥/端点配对、Token Plan429频率或套餐限额；Custom和覆盖地址保守。

403不直接等同密钥错误，404不直接等同模型不存在，目录404不证明生成不可用。

诊断不解析、保存或透传错误body/message；Trace/History及重试语义保持。

选择器显示选中已有模型服务的后台目录失败，SDK资料的显式重试见MS-012，不跳转配置。

配置提交/恢复在实际producer生成typed类别，共享确认携带影响项，不由文案猜测。冲突保留草稿并提示Provider的Ctrl+R或文件页的r；凭据存储、落盘、读取、锁和备份问题分别解释。清理失败附加告警保留主要类别；SDK保存和目录失败继续独立。

同草稿保存错误优先于旧测试，实际修改后恢复revision过滤；长影响列表页内可滚动。

共享确认按模型服务契约绑定当前草稿，实际编辑或显式重载后重新确认，未变化输入及导航保留确认。

证据：网络与操作错误。

证据：配置提交与共享确认。

### MS-011: 模型适用性与预算资料

目录身份只用id，name/display_name用于展示；实际模态、effort按认证/地址作用域读取，三态资料分别表达文本输入/输出、工具、思考和Chat。精确官方SDK端点/ID的官网资料补缺并记录来源，不给Custom或代理推定厂商保证，不生成未发现权限。

明确音频任务保留完整目录但不自动补工作profile；未知ID仍可选并标记，已有不适用profile保留并拒绝新候选，不强停当前实例。旧cache缺metadata仍读取last与偏好。

SDK新profile采用可靠模型窗口及精确官方非思考默认输出，按已知限制收窄；资料不足采用262144/8192客户端兜底。Custom的256k/4k不套SDK，服务最大输出不直接当请求默认。

输出预留与压缩阈值保持合法。旧配置缺省manual，包括恰等于默认的用户值也不推测迁移；新SDK/SIWC profile的窗口与压缩阈值采用auto，输出请求预算独立保留。F6明确采用自动窗口/阈值，F5刷新资料，Enter重新应用运行快照；同作用域保留最后有效接口容量，冲突时整批配置不提交。模式、来源和作用域规则见[自动预算契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md#自动上下文预算与应用)，复验见[人工检查](../docs/guides/model-service-testing.md#自动预算与旧sol配置采用)。

选择器保留三字段详情，空闲提示行区分预算/上限及目录、官网参考、未确认；错误优先，窄窗口按列宽省略。

证据：适用性与预算。

### MS-012: SDK资料刷新、TTL静默更新与成功时间

TUI 与桌面均支持三类 SDK 目录刷新时机：保存非 `custom` 已连接服务后自动触发后台/异步刷新；打开 TUI `/models` 或桌面模型管理时，对缓存缺失或距今超过 24 小时（`CATALOG_REFRESH_TTL`）的已连接非 `custom` SDK 后台静默刷新（先展示本地缓存不阻塞界面，静默失败保留旧资料且不污染错误状态）；随时可通过 TUI `F5` 或桌面「刷新模型」一键手动刷新（不再弹冗余确认）。`custom` 仅在接入编辑中手动查询，不自动建 profile；官方端点 `glm_sdk` 标注为本地 `bundled_reference`。相同服务获取中不重复请求，保存新接入版本取代同服务旧任务。

成功快照记录客户端接受时间；失败、取消、配置/凭据/端点变化保留旧资料与时间。

旧cache缺时间保持未知、last和偏好保留；相对时间与官网核对日期分开显示，时钟倒退不伪装刚更新，小窗口仍优先错误。

刷新补适用/未知的新成员，并按MS-011同步auto预算字段；manual字段、可见性、默认或当前运行模型保持；成功空目录不删profile，新快照缺字段不沿用旧字段冒充本次资料。

完成时重读文件，坏/不可读配置拒收且不隐式修复。

多服务队列仅传播自身成功补profile事务的版本推进，外部修改与认证/地址保护继续有效；Provider草稿版本不推进。

**Evidence**:
- 实现：`src/model_management.rs` — `CATALOG_REFRESH_TTL`、`ModelManagement::refresh_stale_catalogs`；`src/tui.rs` — `open_management`；`desktop/src/renderer/ModelManagement.tsx` — `refreshInBackground`、`scheduleStaleRefreshes`。
- 测试：`src/model_management.rs` — `refresh_stale_catalogs_respects_ttl_deduplicates_and_keeps_errors_silent`；`desktop/test/model-service-parity.test.mjs`、`desktop/test/vertex-key-settings.test.mjs`。
- 证据：目录刷新与版本。

### MS-013: 可选字段隔离与来源差异

模型数组及ID错误仍拒绝整份目录；坏容量、模态、展示名和effort只隔离相应字段，保留有效模型/字段。alias有效值一致时保留、冲突时未知；坏默认不丢有效档位，默认缺乏有效档位可核验时未确认。坏模态未知，不当不支持；合法上下文1保留事实并跳过该自动工作模型，全部成员容量不足时明确提示原因。

缺失字段仍可精确官网补缺，损坏/冲突后的未知字段不自动补成可信资料。合法目录与官网不同采用目录，只派生提示；实际问题以有界类别缓存，不含错误原值，官网差异不写回实际缓存。

旧cache缺issues仍读取last和偏好，问题范围/重复/类别校验保持。所选模型问题可PgUp/PgDn逐条查看，不改模型或搜索；正常高度保留预算、问题及时间，错误优先。

证据：可选字段与来源差异。

### MS-016: ChatGPT账号授权与生产模型接入

账号注册、授权/令牌生命周期、目录与思考选择、额度错误行为归[SIWC服务契约](../docs/contracts/MODEL_SERVICE_CONTRACT.md#chatgpt账号接入siwc)；管理交互归[界面契约](../docs/contracts/INTERFACE_CONTRACT.md)。

配置保存注册引用，账号令牌使用Windows DPAPI记录，网络任务在管理页后台运行；生产模型使用同一注册的有效令牌，复用原Agent及宿主装配的工具，不引入外部Agent运行时。

账号列表只接纳已签发client和已验证身份的注册，失败/取消attempt保留代数但不作为账号；UI编号明确区分身份。技术回归不代替真实OAuth和订阅资格验收。

证据：SIWC 授权与生产接入。

证据：登录端口隔离。

### 切换到更小窗口的首轮压缩

空闲时在桌面输入栏选模型，或 TUI 用 `/model`；也可在 CBA 启动时用 `--resume <原对话ID> --profile <更小的配置ID>`，再发送下一条。验收前先在此版本用原大模型成功完成至少一轮；旧版留下的普通采样不带上述稳定身份。没有新的按钮，也不会改已在运行的轮。只有这条请求结合旧历史确实超过更小配置的输入容量，且能按原实例重解析资格时，才用旧配置单发一次普通摘要；新输入、显式 Skills 和未采样协作保留给新模型。候选先核目标容量，再写检查点，同轮续跑；不重播工具或自动换第三个服务。

来源是最近实际普通采样关联的内部 `profile/service/model`、协议、思考和已知输入预算，不是显示名或全局默认。重新解析走现有凭据路径；不存密钥/端点、不做新指纹。已在同进程知道旧配置原地改动时拒绝；跨重启只能核现有稳定 ID 和已存字段，不能证明同 ID 的端点从未编辑。旧日志缺可验证身份、上一配置消失或凭据失效、旧 SIWC 涉及续期、或从日志重开后无法辨明协作已采样时，不尝试隐式摘要并保留原事实。小模型仍装不下摘要或终止时不静默截尾。

证据与复验边界 · [持久恢复契约](../docs/contracts/PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)

### MS-019: 模型用量与缓存命中观测

`TokenUsage` 可携带 `cached_input_tokens: Option<u64>` 与 `cache_write_input_tokens: Option<u64>`；`None` 表示供应方未报告，`Some(0)` 表示明确报告为零。Responses（Custom 与 SIWC）读取完成响应的 `usage.input_tokens_details.cached_tokens`/`cache_write_tokens`；原始 Chat JSON 读取 `usage.prompt_tokens_details.cached_tokens`/`cache_write_tokens`；SDK Chat 读取 genai 映射的 `prompt_tokens_details.cache_creation_tokens`（Anthropic 语义的缓存写），固定 DeepSeek/MiMo 没有该指标时保持未报告。字段缺失、`null` 或类型不符均解析为 `None`，不改变既有请求接受、重试或 History 语义。

`/usage` 使用统一公式：`uncachedInput = provider input - cacheRead - cacheWrite`（下限 0），`billedInput = uncachedInput + cacheRead + cacheWrite`，缓存命中率 `= cacheRead / billedInput`，显示一位小数并注明分母为计费输入。缺失 cacheWrite 按 0 参与计费输入且不显示缓存写字段；缺失 cacheRead 显示“未报告”，不当作零命中；缓存合计大于供应方输入时显示“数据异常”。会话行聚合主线程普通已接受样本与轮前缩窗实际报告的旧模型摘要用量；同模型自动/手动压缩的用量在持久记录中单列，不纳入现有缓存命中分母；压缩摘要进入后续上下文；子 Agent 用量独立且不并入；上次请求行是诊断，不代表会话指标。

每个被接受的普通模型样本产生一次低频率 `ModelUsageMeasured` Trace；响应规范化失败、采样失败或重试中的失败尝试不产生，重试成功只计一次；自动/手动摘要按实际回报单列，即使候选不采纳；轮前缩窗用量仍单列旧模型，不冒充新模型 Step。压后第一个被接受的普通响应关联检查点，若供应方没报告，则明确未报。计量先以独立Thread元数据持久化，再发布当前进程的低频观察；Trace不重放，也不进入模型可见History。恢复同一Thread从完整记录恢复累计与最近实际模型；压缩不清零，旧对话缺计量部分明确标记不完整。与 DeepSeek Harness 的已知差异：后者即使请求随后失败也可能计入已到达的 usage chunk，本工程只计已接受样本。

当前局限：genai 0.6.5 将值为零的用量细节归一化为 `None`，因此 SDK Chat 中显式为零的缓存细节仍无法与未报告区分；该字段缺失时 DeepSeek 顶层 `prompt_cache_hit_tokens` 会被读取，不再一律显示“未报告”。

Desktop 用量面板在本对话累计与最近请求中分别显示缓存命中率，分母沿用已有计费输入；未报告显示“未报告”，零输入显示“—”，缓存合计超过计费输入显示“数据异常”。十进制用量字符串用大整数计算，一位小数舍入不丢失 u64 精度；不新增用量请求或模型调用。

自动化回归覆盖三类 wire 解析、缓存写缺失/零/畸形、Agent 接受/失败/重试与压缩语义、主线程与子 Agent 隔离，以及 TUI 三语用量渲染。Desktop 实际面板的累计/最近命中率、未报告、零值、异常、大整数和舍入由 `desktop/test/e2e/usage-panel-headless-check.mjs` 覆盖。

### MS-021: 接入生命周期与按轮采用

`/configure` 已配置接入F4与桌面「服务 → 断开」都移除选定本地接入及关联模型，不保留主动断开条目；只清命中的默认、目录及偏好，不动历史、其他接入或可能共享的系统密钥/账号授权。SDK换Key在编辑，Custom Ctrl+K清认证不等于断开；F8隐藏只影响日常列表。当前轮不取消，各主/子方新轮前按既有规则读取，不需要手动应用或重启。

**Evidence**:
- 模型接入实例、精确断开及Custom目录。
- 生命周期与按轮读取。

## Impact Surface

| 修改 | 回归 |
| --- | --- |
| 配置、选择或启动装配 | MS-001；CLI、managed空白/恢复及token容量 |
| OpenAI SDK、Responses配置或协议适用性 | [协议 MS-014/002](model-protocols.md)、MS-011；正式工具/恢复、完整raw终态、Off参数、目录/预算、旧cache和密钥表单 |
| 模型身份展示 | tui-conversation；输入区状态与模型选择器投影 |
| 文件接受、确认应用、运行快照或切换恢复 | MS-003、MS-004、MS-005；manager/runtime/UI与共享执行域回归 |
| 独立测试、取消、结果作用域 | MS-006；probe真实本机wire、manager凭据/版本、UI按键 |
| 错误事实、官方作用域和用户提示 | MS-010；SDK/custom/目录wire、原retry、Agent/Trace/History、TUI/probe |
| 目录适用性、资料补缺或新profile预算 | MS-011、[协议 MS-007](model-protocols.md#ms-007-明确声明的chat思考与状态续接)、MS-008、MS-009；精确作用域、三态、完整目录、旧配置/缓存与选择器提示 |
| SDK资料刷新、时间或任务版本推进 | MS-012、MS-009、MS-010；真实本机GET、完整快照、旧设置/成功时间保护、坏文件/认证及多服务队列 |
| 可选资料字段解析、部分接受或来源差异 | MS-013、MS-011、MS-012；身份失败、alias/effort/模态、未知与补缺边界、缓存、旧设置及资料问题阅读 |
| 用量缓存读/写解析、压缩事件排除或 `/usage` 数据 | MS-019；Responses/Chat wire、Agent 接受/压缩/失败、主线程隔离与 TUI 三语回归 |

## Verification limits

- Strata真实Chat样本已取得工具闭环证据，但没有完成满256K窗口质量评测。
- Custom Responses与普通API按策略支持ResponsesOff或Native，SIWC使用Native；原生reasoning/message/function_call状态受严格准入，其他输出类型明确拒绝，不宣称所有模型兼容。
- OpenAI API的自动化证据采用离线替身；用户已有真实对话与故障复测反馈，具体范围和待验证项由[STATUS](../docs/STATUS.md)及交付记录维护，未完成全模型或满窗口质量验收。未知ID不推断协议、工具、容量或none支持；精确官网资料不增加账号权限。用户已反馈SIWC真实登录通过，首次线上协议错误已离线复现/修复，用户确认修复后验证通过，进度归STATUS；首版使用本地摘要建立新上下文，远端压缩Deferred。
- 用户已报告MiMo自定义测试通过，并确认共存及首项调整验收通过；此前MiMo Token Plan SDK工具与同Thread回切真实通过，严格391问答样本未通过。MiMo API SDK和DeepSeek SDK不宣称真实生成验收；本轮思考云端样本以人工测试记录为准，满窗口质量未完成。
- Google Vertex AI 的动态 ADC Publisher 目录拉取、API Key 经 `models.dev` 动态目录拉取、Desktop/TUI 24h TTL 静默刷新及桌面服务模态弹窗当前仅具本机回环/单元回归证据，真实 Google Cloud 线上调用与 Windows 桌面实机 GUI 交互仍待验证。

运行步骤见[人工测试流程](../docs/guides/model-service-testing.md)，结束的真实样本见验收归档，进度只看STATUS。
