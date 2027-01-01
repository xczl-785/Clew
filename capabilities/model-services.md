# model-services

## Quick Read

- **id**: `model-services`
- **name**: 可配置模型服务
- **summary**: 从单一应用配置管理SDK专项及自定义模型与独立凭据，Provider配置与模型选择独立，支持Custom草稿测试和同会话切换。
- **scope**: 固定厂商 API、ChatGPT 账号、Gemini Developer 与 Vertex AI、自定义兼容接入的认证、管理、目录、切换、验证与失败恢复。
- **entry_points**: `/models`、`/configure`、`--config`、`config path/restore`、`--profile`、`AppConfig::resolve_model`；[桌面「设置 → 模型与接入」](desktop-local.md#设置与模型)
- **shared_with**: `agent-runtime`、`tui-conversation`、`model-protocols`、`desktop-local`
- **verification**: Windows 库、主程序、配置与日志 CLI 已覆盖 state/cache 分离。真实服务的体验范围见[验证边界](#verification-limits)。

接入管理、配置事务与身份由本页维护；完整响应、流式协议及状态续接见 [model-protocols](model-protocols.md)。MS编号跨两页保持唯一；本页用量观测为MS-019，协议页MS-017为Chat可空工具增量。产品提示随[界面语言](internationalization.md)切换，下文中文提示含义不限定当前语言。

按操作进入[配置与选择](#配置和选择)、[保存与恢复](#配置提交与恢复)、[断开与刷新](#接入生命周期与按轮刷新)、[工作模型](#空闲模型选择)、[目录](#模型目录与可见性)、[预算](#自动上下文预算与应用)、[计量](#模型用量计量)或[认证与代理](#认证与传输)。

## 行为规则

表单布局与交互见[界面契约](../docs/contracts/INTERFACE_CONTRACT.md)。Agent 循环、History 与工具权限继续由既有领域契约拥有。

### MS-001: 启动配置决定服务和模型

单一应用配置文件保存服务、命名profile及默认profile。默认位置为用户主目录下的`~/.clew/config.json`（Windows从`USERPROFILE`解析，Unix从`HOME`解析），不探测旧平台目录或采用XDG数据根。`--config`显式选择另一文件，不隐式合并，也不从绑定目标仓库搜索。不将配置或密钥写入Thread。

#### 配置和选择

- 默认本地目录由不可变`LocalDataRoot`统一派生；内部可显式注入应用根，路径查询不产生写入。运行时不自动迁移旧数据，维护脚本与路径解析分离。`--config`、配置sidecar、备份及SIWC账号目录使用选定配置文件的位置与身份语义；不提供公开应用根覆盖参数。
- 服务/profile map key是稳定标识，可选`display_name`只负责展示；改显示名不破坏服务、默认或凭据引用。服务保存API根地址、认证及受限服务选项；profile保存模型ID、显式协议、上下文预算、请求输出预算/预留、压缩阈值与等待参数。profile容量是用户运行设置，目录中的服务容量上限是独立资料，二者不能相互替代。

- 服务 `backend` 显式区分 `custom`（省略时的默认值）、`openai_sdk`、`chatgpt_siwc`、`deepseek_sdk`、`mimo_api_sdk`、`mimo_token_plan_sdk`、`opencode_go`、`kimi_sdk`、`glm_sdk`、`minimax_sdk`、`gemini_developer`、`google_vertex` 和 `anthropic_sdk`，见 `src/app_config.rs` 的 `ServiceBackend`。SDK 与 Custom 共用模型列表、凭据、默认、验证及切换入口，不按模型名称推测接入类型。
- 固定标准 API：Kimi国际`https://api.moonshot.ai/v1/`、GLM国内`https://open.bigmodel.cn/api/paas/v4/`、MiniMax国内`https://api.minimax.cn/v1/`，各自显式认证、空extra_body，默认ServiceDefault。Kimi仅装配已核实三款K3 Responses模型；GLM/MiniMax使用Chat。Coding Plan、套餐、其他地区不隐式混用，尚未接入百炼标准 API。
- OpenCode Go为独立固定接入，base是gateway根`https://opencode.ai/inference/go/`，生成追加`openai/v1/responses`，目录追加`v1/models`；显式覆盖地址也按gateway根语义解释。只使用Responses、显式Bearer认证及空extra_body，不自动改成Zen/按量服务或其他协议。新建目录profile默认ServiceDefault，按真实资料初始化容量，不硬编码模型成员。
- MiMo API与Token Plan分别保存服务认证，默认端点分别为`https://api.xiaomimimo.com/v1/`与`https://token-plan-cn.xiaomimimo.com/v1/`；二者可复用SDK的MiMo适配实现，但类型、身份、冻结配置及测试结果必须区分。不将Token Plan凭据自动尝试API，也不根据认证失败自动切换。
- 界面编辑现有MiMo服务从API改为Token Plan或反向时，必须明确更换认证来源/引用或录入新密钥；不能以“空输入保留旧密钥”静默沿用另一类凭据。失败保留表单草稿。
- SDK 配置名称保持兼容，固定厂商提供官方默认端点与显式认证快照，Chat思考按模型级策略控制；`base_url`可空使用默认，也可明确指定厂商端点或代理。地址覆盖仍经所选固定接入，不改变接入类型。未连接SDK允许保存为none认证，运行与目录准备明确拒绝；任意服务参数及不匹配协议仍拒绝。Custom允许空密钥/none认证，按显式协议请求，服务是否接受由实际调用决定；失败不自动切换类型。
- 固定SDK的新建推荐协议与合法协议分开判断；已核实官方DeepSeek Flash/Pro新profile使用Responses/ServiceDefault，旧显式Chat保持原值。未知模型或覆盖端点继续旧Chat默认，不推定厂商全部模型支持Responses；Custom 显式选择 Chat Completions、Responses 或 Anthropic Messages。MiMo两产品精确v2.6文本模型的新建官方profile同样采用Responses/ServiceDefault，既有Chat不自动改写；无档位资料时思考选项只表达开关；目录或用户声明了合法effort档位时原样保留，不按厂商名裁剪。
- 默认profile与`--profile`参与启动选择，受管入口的完整优先级见下文“空闲模型选择”。无有效选择时托管TUI进入选择/修复；文件恢复入口`tui --resume`要求有效默认或显式profile。所有厂商都通过具名服务/profile接入。
- 无效profile、地址、容量和协议明确失败，不自动换服务或协议。认证在创建新Thread前检查；托管空白页可在尚未提供云端key时打开。
- Desktop 模型表单提供图片输入覆写：`imageInput` 的 `auto` / `enabled` / `disabled` 对应 profile 的 `image_input` 三态策略；旧配置和未传字段的保存草稿默认 `auto`。设置读取返回已保存策略，不以模型名称推测覆写值。
- Custom 接入可以选择增量工具声明（服务级 `additional_tools`，默认关闭），保存不发探测。仅启用的 Responses 模型使用增量；同一服务上的 Chat 模型仍用固定 MCP 派发入口。替换自定义端点时不默认继承旧端点的选择。官方 OpenAI SDK 只在官方路由按精确模型 ID 读取已核对能力；ChatGPT 登录使用独立条目，不复用 SDK 假设。参考数据见 `assets/official-responses-capabilities.json`；官方模型列表未公开此字段，不猜未知模型或代理端点，普通 Responses 退回完整工具表。
- 主模型和自动压缩默认使用同一已解析profile与接入类型，但分别持有请求实例。模型容量以客户端配置和服务实际窗口一致为条件，估算不冒充精确tokenizer。

自定义 **Responses** 或 **Anthropic Messages** 单个模型可在模型设置显式启用「允许工具回图」，缺省关闭。这个选项与用户图片输入、服务级增量工具声明独立。更换模型或协议不会沿用旧确认；保存本地配置不探测端点、没有自动试发。Chat 不出现此开关也不接受开启值。

内置 SDK 的模型配置可保存固定协议或「自动」。找不到旧记录的显式选择来源时，不把已有 `chat_completions`／`responses` 改成自动；缺少协议值及明确 `auto` 才走自动。新目录生成的 SDK Profile 默认自动。官方接入优先选择已核实该模型可用的 Responses，否则沿接入有据可用的 Chat；自定义／旧代理地址不借官方能力推断新协议。现有模型编辑可以切换策略，生效协议由同一 Rust 规则确定并在回合准备时冻结。不会因为一次请求失败就改用另一协议，也不向新协议重放不兼容的原生状态。

TUI `/configure` 提供各固定接入和独立的 OpenAI API 密钥表单，普通 API 认证与订阅登录分开。Go 请求的稳定会话身份、厂商的思考档位和状态回放分别见[提示缓存亲和](model-protocols.md#提示缓存亲和)与[协议能力](model-protocols.md)。

### MS-004: 单一配置提交与独立凭据基础

凭据更换、平台支持与密钥清理见[认证与传输](#认证与传输)。实现见 `src/credentials.rs` 的 `CredentialStore` 和 `src/desktop_data/model_setup.rs`。

#### 配置提交与恢复

- 文件缺失可形成空文档但不创建文件；文件格式、数值或引用错误保留为读取错误，不用默认文档重写。认证缺失不属于结构错误；有效配置仍能保存并列出该模型。
- 编辑与文件入口共用可编辑文档。提交先验证完整文档，持有配置专用跨实例文件锁，比较读取时的原始文件版本，再以同目录临时文件受控替换。冲突不覆盖外部改动；无关有效设置（包括工具参数）完整保留。
- 替换前保留有效旧文件于`.bak`；修复坏文件时保存原坏内容于`.rejected`，不以坏内容覆盖有效备份。`config restore`明确恢复备份，并遵守相同版本/锁/写入规则。持锁且确认版本后，自动清理本配置的崩溃遗留临时文件。
- 应用写入配置、锁、临时文件及备份不得进入绑定只读仓库；解析缺失父级、`..`及符号链接后，在创建目录和锁之前拒绝。非协作外部编辑器仍可能在最后版本检查与替换之间竞争，不承诺绝对无丢失。
- 不提供旧厂商参数、旧配置导入或环境文件加载；环境认证只读取指定进程变量。显式`--config`选择的文件与默认文件遵守同一规则。
- 工具调度参数保持启动生效，不因模型管理重建执行域。回归范围见[影响面](#impact-surface)。

### MS-005: 托管模型管理与修复

TUI 的 `/models` 和 `/model` 共用工作选择器，`/configure` 独立管理接入，F2/F3 不在两者之间跳转。共享服务密钥修改也须确认影响。独立文件修复页返回后保留 Provider 草稿，旧高级表单、裸管理列表和专属命令已退役，配置文件仍可设置高级参数。

#### 模型管理与配置修复

配置表单、默认初值及导航由[模型管理交互](tui-conversation.md#模型管理交互)规定；以下规则约束所有管理入口的提交、修复和错误结果。

- 保存不改变当前profile选择，地址、认证及模型设置在下一Turn自动采用，不增加待应用操作。三类已保存接入均可断开；启动默认可编辑配置，删除命中默认时同事务清空，应用不自动换服务。
- 首次提问前认证失败保留问题草稿，不创建Thread或伪造Turn；已有失败Turn仍由原领域事实表达。活动Turn拒绝管理操作和切换。
- 表单按打开时的版本提交，后台接受新版本不能消除旧表单冲突；失败保留草稿。明确重载后可保留用户修改字段、采用最新未改字段，再重新确认保存。
- 托管启动面对坏JSON或已知路径读取错误仍可进入管理/修复。未读到内容的状态区别于文件缺失，成功重载前不得提交或恢复以盲覆盖；运行重载失败保留旧有效设置供管理展示并显示文件错误，新Turn必须因最新配置错误拒绝运行。配置路径无法解析、目标仓库不可绑定或终端无法初始化仍明确失败。
- 配置页可按明确操作打开系统编辑器、重载、恢复或新建空配置。新建须确认清空范围；绑定仓库中的配置也拒绝通过应用打开外部编辑入口。密钥不预填、不回显；保存、放弃和退出明确处理未保存输入。
- 配置提交与文件修复返回明确的结果类型。共享修改属于需确认而拒绝本次提交的独立结果，携带受影响模型；界面只匹配该结果，不用错误文字触发确认。版本冲突、无效配置、不可读、凭据存储、文件写入、路径保护、占用和备份不可用分别归类；普通错误即使含“共享”也不能授权确认。
- 共享确认只适用于提示时的Provider草稿及其配置版本。任何实际字段或协议变化，包括密钥、模型与容量编辑，均使确认失效；再次保存重新计算共享影响并按需提示。修改后改回原值也不恢复旧确认。焦点、光标、滚动、空粘贴和被拒绝或未改变内容的输入不使确认失效；同一未变化草稿保存失败后可保留确认重试。显式重载清除确认，外部配置变化仍由原版本检查拒绝，不能靠旧确认授权新的影响范围。
- 版本冲突保留草稿：Provider提示Ctrl+R，文件页提示r重新加载。凭据创建失败不改变配置或旧引用；提交失败后的新引用清理失败保留原错误类别并附加告警，不当作远端认证失败。备份缺失、不可读或无效属于备份不可用，不引导为修改模型协议。
- 同一草稿的保存失败反馈优先于已有测试结果，实际修改草稿后解除该优先级；probe revision保护与通过标准不变。长共享影响列表显示总数并可在当前弹窗按PgUp/PgDn或反馈区滚轮阅读，保持输入焦点，不新增管理页面。

模型/思考选择与接入配置采用共享模态弹窗布局，原对话背景保留并弱化；页面尺寸适配宽、窄、短终端，背景输入光标隐藏。只调整呈现，既有管理按键、业务命令及选择/保存语义保持。

工作模型弹窗的搜索框显示原生编辑光标，键入和粘贴即时过滤，中文长输入保持光标可见；模型与思考列表支持视口滚轮、悬停反馈及左键沿Enter路径选择。鼠标行映射取自真实绘制区域与ListState offset，分组标题不可选，单行视口可跨分组滚动。

模型搜索字段回归：`search_matches_model_and_connection_names_without_protocol_details` 验证仅模型/接入显示名称参与匹配，协议字段不导致误匹配，大小写、清空及可见性规则保持。

### MS-006: Custom草稿连接验证

管理层只在内存中为该次探针冻结一次新密钥。草稿连接测试不改变当前模型或启动默认。

#### 独立验证

- 当前配置界面的独立验证仅提供Custom草稿的测试连接；旧已保存profile的问答/工具测试入口与结果投影退役。模型协议层的工具往返能力仍由正式请求与wire回归验证。
- Custom表单的测试连接使用当次草稿、协议与解析认证快照，通过正式ProductionModel执行固定小问答探针；结果显示在弹窗内。不自动保存配置或新密钥、不创建研究Thread、不发布工作模型。草稿变化、取消或退出使旧结果不能成为新草稿的有效证明；测试失败保留输入，仍允许独立选择保存。
- 验证最长180秒，可取消；退出管理owner也发出取消。结束本地等待不宣称服务端已停止。
- 草稿结果绑定revision、模型ID、目标服务设置与当次解析的认证快照；目标服务或凭据变化使旧结果过期，无关配置更新不作废结果，迟到结果不成为新版本的有效证明。结果仅在进程内保存，不写密钥或结果到配置。
- 保存、测试、使用和默认相互独立，未测试也允许使用；一次样本通过不证明长期可用、满窗口质量或摘要质量。

### MS-008: Provider配置与后台目录补全

`/configure` 将接入分为 SDK 和 Custom，已配置项以绿色勾选标明。SDK 可填写 API key 和显示名；Custom 可先留空模型，或填写首个模型、协议与容量。界面上的 `OpenAI Chat Completions`、`OpenAI Responses` 对应 `chat_completions`、`responses`，也可明确选择 Anthropic Messages。Custom Responses 的默认缓存字段及拒绝行为见[提示缓存亲和](model-protocols.md#提示缓存亲和)。

Desktop 的 Custom 新建模型及编辑表单均可选择「图片输入」，非账号型 SDK 模型也可编辑。三态覆写策略见[配置和选择](#配置和选择)。

证据：`src/desktop_data/model_setup.rs` — `image_input_reads_saves_and_defaults_for_legacy_drafts`、`image_input_sdk_override_preserves_service_and_model_settings`、`image_input_legacy_config_reads_as_auto_and_invalid_policy_is_rejected`；`desktop/test/model-settings.test.mjs` — `image input policies survive draft validation and the settings bridge`；`desktop/src/renderer/ModelManagement.tsx` — `CustomServiceDialog`、`ModelProfileDialog`。

新生成SDK profile分离300秒流式空闲超时与3600秒总期限，正常持续输出不在第300秒被强停；已保存的用户超时设置不改写。思考控件统一按模型能力与实际协议表达，不使用厂商名单决定是否出现。

模型管理视图按服务解析可用性和目录认证作用域，同次构建复用结果；模型能力直接从已接受的profile和目录资料派生，不逐模型重新序列化/解析完整配置。复用仅限单次视图，不跨刷新缓存密钥。SIWC周期账号列举在资料不变时不触发全局视图重建，也不显示后台加载跳变；显式刷新和真实状态/用量提示变化仍更新界面。离线回归覆盖5/140/500模型的每服务凭据读取次数及账号不变/变更/失败路径。

### MS-021: 接入生命周期与按轮采用

TUI 的 F4 断开选定接入，F8 仅控制日常可见性。桌面使用「服务 → 断开」。

#### 接入生命周期与按轮刷新

- 接入实例由稳定ID区分，SDK类型、显示名与端点不是唯一键；同SDK同端点也可各用独立凭据与目录。同名提示但不覆盖，必要时以端点主机或短标记区分；默认不用内部长ID作为显示名。不迁移现有ID。
- 桌面服务设置按「已配置的服务」「需要处理」「可连接」呈现。正常保存的保护引用、非空环境来源和合法免密 Custom 不附加「无法验证／未验证」警告，也不因此声称已通过远端调用；已知缺环境凭据、账号需授权或平台不支持等保留具体原因。设置投影不读取系统 Key、不触发提示、不探测远端，实际请求仍在原凭据边界解析。工作模型资格、实际启动准备和历史快照不由展示分组改变。
- 在桌面「服务」和 TUI `/configure` 中，主动断开同一事务移除选定接入、所附模型（含隐藏项）及恰好命中的启动默认，不留主动断开的服务行，也不替用户选另一模型。确认针对实例和当前配置版本；内置入口仍能新接入，新实例不会复用旧ID。凭据缺失、验证失败不触发自动删除。
- SDK换密钥在编辑，不用先断开。Custom可编辑连接信息或换密钥，既有显示名可编辑，稳定接入ID与凭据引用不变；可先保存接入、之后添加模型。TUI Ctrl+K仍可明确清空Custom认证，此操作不等于断开。模型选择、连接检查与配置保存独立。
- 保存、断开和删除不检查或中断正在运行的其他Agent轮。旧轮内存快照可以继续请求；厂商拒绝时按正常失败结束，不承诺远端撤销。各实例选择的配置在自己下一轮前读取，不增加进程间使用者登记。
- 原选择的工作reasoning在文件原策略未变时保留；文件策略改变则下一轮采用新值。模型更新只替换模型、压缩、容量、等待参数及用量身份，不重建工具执行域，不重置权限、规则或Skills。自动轮前刷新失败不能套用显式模型切换的旧模型回退。
- Reviewer按审批Session绑定该轮模型，不修改共享broker策略或取消其他会话pending；该轮标题使用其捕获的模型配置。SIWC仍冻结注册引用并按请求取短期token，Clew本地断开不会撤销该账号的共享授权。
- 断开精确清理本配置中该实例的模型目录、偏好与关联last，保留salt和无关记录，不删除主/子会话历史、工具事实、备份、系统密钥、共享授权或环境变量。清理失败明示配置已移除、缓存清理待完成；重载最新sidecar再重试，不回滚已提交配置。目录和探针按目标服务作用域核对，OAuth完成时重读并合并最新配置，迟到结果不能复活已断开的接入。

### MS-003: 托管TUI空闲切换模型

可选启动依赖（Skills 发现目录、用户/项目说明、MCP 语义配置）失败不阻断新建/重开会话，TUI 与 Desktop 给出非阻塞提示；不可用组件不被安装，项目说明刷新失败时清空旧说明，后续轮次仍可重读恢复。权限规则、线程写入与身份校验仍严格执行；整个配置 JSON 结构损坏不自动猜测修复。未知输入容量使用 200k 窗口/32k 输出预留的安全回退。

在空闲会话的选择器中，Esc 退出并保留原选择、草稿与历史阅读状态。已确认的工作选择不改配置文件中的原始 reasoning。历史不兼容原因经 `ModelErrorReason`、`SessionPreparationError` 和 `ModelSelectionError` 到达选择器，未分类错误保守展示。用户已验收错误反馈，离线回归见 `native_history_projection_admission_keeps_durable_facts` 与 `selection_feedback_renders_reasons_and_actual_recovery_outcome`。

#### 空闲模型选择

- 托管TUI可用`/models`、`/model`选择已接受配置中的profile；显式TUI入口使用`--profile`，不把模型菜单命令发送给模型。
- 活动Turn拒绝切换，Esc仍请求当前Turn取消。当前profile且运行配置相同是no-op；按接入名称分组并支持搜索，选模型后选择实际思考选项，Enter直接应用并返回，不另弹普通切换确认；无思考能力跳过该页。模型详情只显示Provider显示名、模型显示名及接入协议，按终端列宽在尾部省略；不解析完整identity字符串，也不附加SDK类型后缀。最终选择绑定ID、策略和文件版本，再核对实际文件；缺少认证/无效配置保留原选择并显示原因。
- 空白页选择不创建Thread；已有会话切换重开同一Thread、创建新Session并继续共用原工具执行域，旧执行资源不能因切换而被当作已退出。
- 全局默认只为新对话提供初始模型：显式启动 `--profile` 优先于已配置默认；没有显式默认时才采用最近成功、作用域仍有效的工作 profile。日常切换不会改写 config.json 的启动默认。已有根 Thread 的已确认选择即时按 Thread 持久化，包括 profile、服务、模型、协议和思考档位；不等待下一次采样，不记录凭据。普通切换、释放、重启和 `--resume` 恢复目标 Thread 的选择，只有显式 `--profile` 可覆盖。无独立选择的旧 Thread 可从最后一次可验证的普通采样恢复；非空且无法确定或原接入已失效时保留对话，提示重选，不无声切服务。空白且未绑定的 Thread 可采用新对话默认。取消或失败不写选择。目标历史投影失败时可明确选择新对话；跨协议或无法原生复用本身不构成失败。
- 自动检测与显式重载采用相同接受规则；活动Turn保持冻结快照，主推理、压缩、所有Step与重试不混用新配置。每个主/子Agent真正执行新Turn前重新读当前文件并解析该profile及认证；仅格式、显示名或默认变化不要求重建模型。排队在执行时读取，steering、Step、重试和压缩仍用本轮快照。根 Thread 的独立模型与思考选择不因共享档位或启动默认被覆写；同一 profile 原地修改模型 ID 或协议时，先按当前配置只读校验历史；兼容则自动跟随并提示，服务 ID 变化仍需重新选择。目标 profile 已删除或历史不兼容时只读打开目标对话并引导重选，不恢复成另一条对话或换供应商。相同凭据引用的值也重新解析；读失败、未连接或原profile不存在时明确报错，不用last-good/旧快照执行新轮，不自动换默认。
- 当前引用被外部删除时保留历史但阻止下一次提问，须选择有效模型；不得静默继续被删除的选择。显式选择候选装配失败用原冻结配置重建同Thread的新Session；回退也失败时保留Thread身份与明确恢复错误，后续提问不能自动创建另一Thread。
- 已准备连接的 SDK、账号登录、Custom、Gemini 统一以选定的协议约束和该连接的证据判定能力：用户附图与工具回图互不授予；只有 Responses 可启用增量工具声明；只有 Custom Chat 仍用固定 MCP 调度入口。保存的覆盖只能作用于该连接允许的传输形态，未知能力不会因为协议可编码就自动开放。GUI/TUI 与发送准备共用有效协议和思考档位解析；协议只规定字段形态，不证明该模型有可选档。
- 历史准入和生产发送共用model内只读投影。非法源状态、Call/Output不闭合或编号关联损坏以HistoryProjectionInvalid安全提示，不透传历史正文；跨协议本身不是失败原因。模型选择反馈按实际结果区分候选拒绝、原配置恢复成功、原配置恢复失败；本地准入成功不代表服务端接受，后续HTTP失败不自动切回或换厂商重试。显式新对话入口继续可用。

普通OpenAI Responses同样进入思考选择页：档位按实际目录或精确官网证据生成，只有明确支持none才显示关闭；未知能力至少提供服务默认并保留已有未确认策略，不因跳过思考页强制关闭。已确认不能关闭的OpenAI模型，其旧Off只在工作选择中修正为服务默认，不覆写原profile。

Custom Responses按协议进入同一原生思考选择页。接口实际effort档位优先；接口没有有效档位时采用profile的可选`responses_reasoning_levels`列表（仅custom/responses，合法非空token且不重复，支持连字符和下划线，标注用户配置，不构造默认档位）。均缺失时显示未知，并提供注明未经验证的标准档位与关闭；服务默认不发送effort，不等同强制开启。已知档位只有包含none才显示关闭。新建Custom Responses表单默认ServiceDefault，既有保存策略不迁移；从Responses显式切换Chat时重置为Off并清除Responses专有档位，避免把原协议参数当作Chat声明。保存、选择与应用仍独立。

### 模型目录与可见性

Kimi/MiniMax使用已文档化的动态目录；GLM官方标准地址采用三款已核实5.3型号的官方参考成员，`membership_origin`独立记录来源、核对日期和URL，并在选择器展示。参考成员不代表账号实测或权限，容量和思考字段仍按OfficialReference补缺，不伪装为Catalog事实；旧缓存缺少成员来源时保持None。GLM覆盖地址不猜GET /models，明确提示显式配置profile，保留已有服务和目录失败语义。下文“静态资料不增加目录成员”约束其他动态目录，GLM这一显式参考模式除外。

- SDK与自定义按所选端点请求只读模型目录，认证与端点作用域独立，20秒期限且可取消；不运行生成请求或推断另一接入类型。目录信封与模型数组须有效，非法信封保留旧快照/成功时间；坏ID行跳过、重复ID保留首条；`name`/`display_name`只展示，不能修复身份。

- service及profile可选`visible`省略为true，两者均可见才显示于日常模型列表；配置管理始终显示隐藏service。隐藏不影响当前/默认/绑定profile运行，不删除认证；精简编辑保留已有可见性。发现成功、已配置、缺认证与草稿实际测试结果分别判断。
- 桌面工作模型下拉进一步按宿主现有凭据资格显示可选项，不显示已断开、需重登、缺环境凭据或宿主不能确认的候选及其折叠组；未知不被描述为确定断开。Custom无认证、受保护引用已配置、存在环境凭据和就绪账号仍按原资格可尝试，不意味着已经通过线上测试。原选中项失效时单独保留身份和实际原因，不静默换默认；此筛选不删除配置、目录、工作偏好或历史模型标签。无可选项显示管理入口，搜索不到只显示无匹配。

### MS-013: 可选字段隔离与来源差异

- 可选资料按字段校验，缺失/null不当损坏；显式坏字段只隔离本字段，保留其他有效成员/资料并记录有界类型问题，不保存错误原值或响应body。容量alias全部核对：有效值一致时保留，非法alias可伴问题但不抹去一致有效值；有效值冲突则上限未知。合法context=1保留事实、注明容量不足并跳过该自动工作profile，其他成员继续；全部成员容量不足时无模型入口说明原因，不兜底越过已知上限。
- 目录信封仍须合法；单条ID损坏跳过并warn，重复ID保留首条，不使整份目录失败。Anthropic分页请求limit=1000，不按返回行数拒收；未提供has_more按false，只有true时要求有效last_id游标，不要求其与首尾行ID相等，非model行跳过。
- Custom顶层input_modalities为null时继续查询architecture.input_modalities；models.dev损坏模态列表保留未知，不冒充明确不支持图像。
- 合法模态列表明确没有text才表示不支持；坏列表/元素为未知。展示名非法、空、过长或含控制符时采用有效备用名称或ID。effort档位接受字母、数字、连字符和下划线组成的非空token，不按厂商或既有档位白名单裁剪；档位与默认分别校验：档位有效而默认不属于其中时保留档位、默认未知；合法默认但没有有效档位可核验时标未确认，不称格式错。坏档位不变成不支持，也不改变协议方言准入。

- 官网补缺只适用于未提供的字段；损坏/冲突后未知字段阻断对应补缺，默认档位未确认不能悄悄补high。合法实际字段与精确官网参考不同仍采用实际值，差异只作派生提示，不称API错误或写进实际目录缓存。实际问题每模型最多18条且去重，派生投影最多26条；旧cache缺issues仍可读取last/偏好，异常问题数组拒收并沿原缓存降级规则处理。

可通过 PgUp/PgDn 逐条查看所选模型的问题，不改变选择或搜索。常规高度保留预算、问题及时间，错误优先。

### MS-011: 模型适用性与预算资料

- 当前Agent适用性分别核对文本输入、文本输出、函数工具和profile所选Chat/Responses协议，能力表达支持/不支持/未知；文本兼图像模型仍可用于文本Agent。端点有效字段优先，官网仅按官方SDK端点和精确ID补缺，带URL与核对日期，不按模型前缀猜测，不为Custom或覆盖地址套用官网保证。静态资料不增加目录成员或套餐权限；实际effort可为未知ID提供证据，自定义Chat仍须声明可回传方言，Responses不使用Chat方言。
- OpenAI目录仍只读取实际`/models`成员；新profile保存自动协议/ServiceDefault，按有效规格选Responses。精确GPT-5.4、GPT-4.1、GPT-6.1 Sol及已核对快照可按各字段已核对资料补缺；目录成员均可生成profile，已知非文本或工具能力不足作为提示，不硬拦用户明确选择。初始输出8192属于客户端预算，不称OpenAI默认；旧配置缺少预算模式时按手动保留，可见性、默认和当前选择不迁移。缓存新增Responses证据可缺省，旧缓存保持未知，不把旧Chat证据冒充Responses保证。

- 目录同步创建缺失SDK profile，并更新已有profile明确标为auto的预算字段：上下文采用可靠模型窗口，不统一限制为256k；输出沿用精确官方模型已核对的初始预算（新SDK profile策略统一为ServiceDefault），再受已知输出上限与上下文减1约束。DeepSeek当前精确Flash/Pro为8192，MiMo当前v2.6文本及v2.5-pro为131072、v2.5为32768。资料不明或覆盖地址采用明确客户端兜底262144/8192，不称为厂商默认；Custom留空的262144/32768只适用于Custom。预留等于输出，压缩阈值为剩余输入预算的80%（至少1），不能形成合法预算则失败并保留配置。
- 服务上限独立投影来源，缺资料显示未确认，不将官网示例或默认预算称为实际端点上限；MiMo输出参数包含思考与最终答案，不另加思考额度。旧profile及明确manual字段按用户持有保护，不能凭值恰等于默认推测可覆盖；auto字段按下文预算同步规则更新。之后选择思考模式仍沿用该profile的显式输出预算，不动态套用另一模式的服务器默认值。

能力元数据仅作提示，不作为显式模型选择或目录profile生成的准入条件。选择器空闲提示区分本地预算、服务上限、来源与未确认资料，窄窗口按列宽省略，错误优先。

### MS-012: SDK资料刷新、TTL静默更新与成功时间

- TUI 与 Desktop 保存非 custom 已连接 SDK 后均自动触发后台/异步目录刷新（Desktop 先落盘关闭弹窗再异步刷新，不阻塞提交，也不弹保存/刷新冗余确认）；打开 TUI `/models` 或 Desktop 模型管理时，对缓存缺失或超过 24 小时的已连接 SDK 后台静默刷新（先展示旧缓存，静默失败保留旧资料且不污染错误提示），同时保留 TUI F5 与 Desktop「刷新模型」一键手动入口；官方端点 `glm_sdk` 标注为本地 `bundled_reference`。发现的成员保留并创建工作profile，已知限制与未知能力如实提示，不按元数据启发式静默丢弃。已有profile不删除、不改visible/默认；可靠资料明确不适用时保留行及原因，仍允许用户明确选择，不强停已运行实例。思考选项按模型证据派生，不再按整个厂商一概支持。

- 补齐经完整文档验证及目标服务/凭据作用域核对后提交；失败保留接入及旧有效资料，显式重试入口保持原职责。后台完成不依赖弹窗存活，不以猜测模型名或另一服务替代。

- `/models`选中已有SDK模型时，F5刷新该服务；没有所选SDK时保留缺模型SDK获取入口，不跳转配置。Custom不在工作模型选择器刷新；从桌面保存的Custom接入编辑「查询模型」或 TUI `/configure` 中该编辑页 F5 查询已保存连接，未保存草稿不会被发给旧端点。返回的候选按实例归属，不自动添加或覆盖已有模型；选候选只进入新模型草稿。目录成功不是生成验证，保存模型也不自动选择。同服务获取中不重复发起；不同服务可同时获取。目标服务改动需要重新发现时取消旧同服务任务，无关服务保存不干扰。失败、取消或过期保留旧目录及成功时间。
- 成功接受目录快照记录客户端`updated_at_unix_seconds`，不是厂商返回的模型更新时间。旧cache缺字段显示时间未知，不以加载时刻补造；官网核对日期与目录成功时间分别显示。成功空目录记录为空，但不删profile；新快照缺少字段时不继承旧字段冒充本次资料，精确官网补缺仍按原规则。
- 接受资料前重新读取配置；无效/不可读配置拒绝刷新接受及自动补齐，不能用旧有效文档隐式修复。目录接受核对当前目标服务的端点、协议与认证scope；无关配置变化不作废任务。磁盘缓存写入失败保留有效内存目录并提示，下次可重试，不回滚为旧资料。旧Provider保存草稿仍执行原版本冲突检查。

时钟倒退不显示为刚更新，小窗口优先显示错误。

**Evidence**:
- 实现：`src/model_management.rs` — `CATALOG_REFRESH_TTL`、`ModelManagement::refresh_stale_catalogs`；`src/tui.rs` — `open_management`；`desktop/src/renderer/ModelManagement.tsx` — `refreshInBackground`、`scheduleStaleRefreshes`。
- 测试：`src/model_management.rs` — `refresh_stale_catalogs_respects_ttl_deduplicates_and_keeps_errors_silent`；`desktop/test/model-service-parity.test.mjs`、`desktop/test/vertex-key-settings.test.mjs`。

### MS-009: 跨重启模型接入记忆

- 最后工作profile、成功思考偏好与随机盐保存于所选配置旁的`<配置文件>.model-state.json`；目录保存于`<配置文件>.model-cache.json`，独立读取和提交。缓存缺失或损坏不清除状态，状态缺失或损坏不复用旧缓存身份；不读取或转换旧`model-memory.json`。日常选择不联网；失败保留同作用域有效资料，目标服务、认证或端点变化使迟到结果无效，作用域不同不使用旧缓存。目录缺项不删除已保存profile。

- 缓存是可重建资料，配置文件仍为唯一设置源。持久资料使用系统随机盐及SHA256作用域指纹，不保存明文key/token/ModelAuth；按规范配置来源、服务ID、端点/backend、认证来源及解析值隔离。偏好另含profile稳定ID、远端模型ID、协议、声明与文件原reasoning；显式改文件策略使旧偏好失效，无效偏好降级为配置值。显示名改变不改变稳定身份。
- 缓存读/写失败或损坏安全提示，不破坏模型/配置；重新成功操作可重建坏缓存。写入复用配置锁、配置版本及缓存版本比较和只读仓库路径保护，拒绝盲覆盖另一实例，不保存测试结果或研究Thread。`--config`不能借用另一配置来源缓存。

取消或失败不提交记忆，验证结果只保存在进程内。启动选择与已有 Thread 的恢复优先级见[空闲模型选择](#空闲模型选择)。

### 自动上下文预算与应用

模型能力资料与本地预算分开：实际目录容量优先，精确官方端点/模型的文档资料补缺，首次资料均缺失时使用262144客户端兜底。GPT-6.1 Sol官方API窗口1050000、输出上限128000；初始请求输出8192不随模型上限自动放大。SIWC采用自身目录资料，不套用API上限。

profile的`context_mode`与`compact_threshold_mode`分别取auto/manual；字段缺省为manual，旧配置原数值不迁移。旧程序使用严格配置解析，不认识新增字段；写入自动预算字段后若回退旧程序，须移除新增字段或恢复采用前的兼容配置。新建SDK/SIWC profile两者为auto；Custom表单默认manual。用户通过表单实际修改窗口时将该字段改为manual。高级配置修改数值时应同时指定相应模式，不能保留auto却期待该值永久固定。

`/models`选中SDK或SIWC模型后F6明确采用自动窗口和自动压缩阈值，保留max_output_tokens与output_reserve_tokens；F5刷新目录。采用及刷新保存配置，下一Turn自动采用新模型预算；仍可Enter明确选择模型，当前运行Step不修改冻结预算。页面分别展示预算、模式、已保存来源与当前能力上限。Custom的自动入口暂不开放，但其配置数值保持可编辑。

同作用域下，有效实际容量覆盖旧自动兜底/文档值；实际字段暂缺时不降级已接受的接口容量，也不因刷新失败把有效预算重置为兜底。自动预算保存认证/端点/接入/配置来源的摘要及精确模型作用域，不保存认证本身；作用域变化后重新判断，资料未知采用兜底，不沿用其他作用域的已确认容量。预算来源为catalog/official/fallback；作用域摘要依赖的模型记忆salt随F6接纳持久保存。

auto压缩阈值按`(窗口 - 输出预留) × 80%`重算；manual阈值保留。新窗口与预留、手动阈值不兼容时明确失败，整个配置更新不提交，不静默修改其他用户字段。目录的版本、取消、凭据作用域检查在同步前完成，多个预算更新与新增profile按原配置事务一次提交；仅预算字段更新也必须保存。

复验见[自动预算与旧配置采用](../docs/guides/model-service-testing.md#自动预算与旧sol配置采用)。

### 切换到更小窗口的首轮压缩

空闲时在桌面输入栏选模型，或 TUI 用 `/model`；也可在 CBA 启动时用 `--resume <原对话ID> --profile <更小的配置ID>`，再发送下一条。验收前先在此版本用原大模型成功完成至少一轮；旧版留下的普通采样不带上述稳定身份。没有新的按钮，也不会改已在运行的轮。只有这条请求结合旧历史确实超过更小配置的输入容量，且能按原实例重解析资格时，才用旧配置单发一次普通摘要；新输入、显式 Skills 和未采样协作保留给新模型。候选先核目标容量，再写检查点，同轮续跑；不重播工具或自动换第三个服务。

来源是最近实际普通采样关联的内部 `profile/service/model`、协议、思考和已知输入预算，不是显示名或全局默认。重新解析走现有凭据路径；不存密钥/端点、不做新指纹。同一进程已发现旧配置原地改动时拒绝；跨重启只能核现有稳定 ID 和已存字段，不能证明同 ID 的端点从未编辑。旧日志缺可验证身份、上一配置消失或凭据失效、旧 SIWC 涉及续期、或从日志重开后无法辨明协作已采样时，不尝试隐式摘要并保留原事实。小模型仍装不下摘要或终止时不静默截尾。

证据与复验边界 · [持久恢复契约](../docs/contracts/PERSISTENCE_CONTRACT.md#宿主状态与checkpoint)

### 认证与传输

- none认证请求不发送Authorization，不要求用户配置占位key。Bearer仅在实际请求中发送，配置/错误/Trace不回显密钥。
- 认证来源明确选择`none`、`bearer_env`或`local_credential`。环境来源只读指定进程变量，本机来源只读指定引用；缺失时不回退其他来源。`local_credential.reference`只能包含有界的字母、数字、`-`与`_`。
- Windows 本机 API key 由 Credential Manager 保存，macOS 由系统用户 Keychain 保存。两者使用同一引用契约；macOS 不自动授权、解锁、扫描已有条目。Linux 仍可用环境认证或无认证，不支持该受保护来源，不使用明文兜底。新密钥先保存为新引用，再提交配置；提交失败清理新引用，旧引用与旧密钥不变。清理失败报告未完成结果；替换成功不自动删除旧引用，以保留备份恢复能力。
- 本机loopback服务请求不被系统云代理转发；云服务保留正常代理环境行为。
- 连接与读取空闲超时由适配层执行，请求总期限、重试和取消仍由Agent执行。终止等待不等于服务或底层工具立即停止。

模型推理、目录、认证和连接测试通过 `http_client_builder` / `HttpClient` 统一宿主出站路径（含 Vertex ADC 官方 SDK 的非 metadata HTTP 请求，metadata 保持官方直连），与 MCP 和插件共享[宿主出站网络契约](../docs/contracts/HOST_NETWORK_CONTRACT.md)。环境变量优先级、系统读取、自动代理与 direct 见该契约。按目标 loopback 直连，而非因初始服务地址把整客户端固定为直连。

### MS-010: 接入操作的安全错误提示

- 普通轮在既有模型准备边界确定本地配置/凭据解析失败时，桌面终态使用稳定 `model_configuration_unavailable`，明确尚未发给模型服务；不透传内部诊断。成功准备后清除该本地失败事实，实际服务拒绝、认证失败、取消和手动压缩仍按各自原分类，不以文字猜原因。

- Desktop 的目录和显式连接检查从请求源保留应用定义的白名单错误码（认证、权限、目录／资源不存在、限流、网络、超时、响应格式等），通过设置桥投影为本地化反馈，不传上游正文或任意错误文本。目录结果注明是上次查询，重试成功或重配后撤下；成功读取目录不等于生成调用验证，未知原因用固定回退。
- 正式请求、Custom草稿连接测试及模型目录使用统一的安全失败提示：保留HTTP状态和稳定网络类别，区别操作，不透传原始响应错误体、message、请求、密钥或URL认证/查询信息。缺安全事实时沿既有粗分类生成提示，不猜具体模型错误。
- 只有已确认SDK类型与精确官方HTTPS端点同时匹配时使用厂商语义；Custom、代理或覆盖地址保守处理。已知官方402可提示余额，MiMo401提示核对API/Token Plan密钥和端点，403提示访问限制，Token Plan429提示频率或套餐限额，不编造账号额度或刷新时间。不改变原有重试分类。
- 目录404仅说明目录路径/资源失败，不等于生成接口不可用；目录失败保留已有资料和工作选择。选择器对选中的已有模型服务显示目录错误，所选SDK可F5显式重试；Custom只在自己的编辑场景显式查询，模型选择不增加配置跳转。
- 草稿答案可在简短说明、标点或Markdown中包含独立数值391；只有其他数字或把391嵌在较长数字/标识符中仍是本次样本未达预期，不被当成认证/连接失败；revision、凭据快照和迟到结果保护保持。详细安全事实仅用于实时错误，不新增Thread或Trace正文。

### Anthropic API SDK 与 Custom Anthropic Messages

桌面「设置 → 模型与接入 → 服务」创建 **Anthropic API SDK**，填写官方 Anthropic API Key；连接固定官方 API，刷新目录后到模型选择器挑模型。已有兼容中转站则创建 **Custom**，填写该接入的 API 根地址和本身的凭据／显式无认证，协议选 **Anthropic Messages**，可以直接填发布者模型 ID。TUI 用 /configure 接入、/models 选择。保存不隐式选择模型或发送生成请求；失败可在原服务修复凭据并重读目录。

#### Anthropic Messages 协议

Anthropic API SDK 是上述兼容 SDK 规则的明确例外：固定官方 API，只接受 Anthropic Messages，不允许覆盖地址；中转用独立 Custom 接入。官方目录来自该服务认证的 Models API；Custom 接入只有所有已存模型均为 Messages 时才用该原生目录请求，否则沿原通用目录并支持手填，不为发现模型尝试切换协议。能力依据绑定本机配置位置、接入、端点、认证与协议，省略能力和明确不支持区分。目录刷新不代表真实生成请求已成功。

- 原生 `anthropic_messages` 与 Responses、Chat、Gemini 并列，由官方 Anthropic API SDK 或明确选择 Messages 的 Custom 接入使用。Desktop、TUI 和子 Agent 复用同一配置与适配器。沿原工具授权与撤回拦截，只发送当前顶层完整声明；不使用 `additional_tools`、`call_mcp_tool`、服务端工具或 Vertex/Bedrock 托管版 Claude。
- [原生 Messages](https://platform.claude.com/docs/en/api/messages/create) 固定 API 版本 `2026-10-21`，由专用适配器发送单个鉴权头。正常/失败/截断/Stop 都不提前接纳流内工具；读取结构化限流与硬用量上限，不透传上游正文。缓存断点是可选、显式系统前缀标记，实际用量计入缓存读写，不以发出标记证明命中。
- 用户图与成功工具回图各自需要该模型/路线的确切能力。工具图进入已有 ToolResult 的内容，不变成用户附件；使用 Clew 较小的图像与请求预算，不扩大图片持久化。未知禁止，没有替用户推断模型能力。
- 同路线且重建出的系统、工具和历史前缀一致时，原样保序回放已采信的签名及封存思考；否则保公开内容和合法调用/结果，不重放失效签名。压缩使用现有本地摘要与恢复，不改旧日志或将摘要作为授权。同一已结束 Turn 可按该协议冷开；旧版二进制不能读取含新增原生字段的日志。

思考档位按接入目录提供的模式与档位选择，缺少能力证据时保留服务默认。官方工具回图须有模型目录的读图证据；Custom 单独授权，默认关闭。请求与流式准入见[原生 Messages](model-protocols.md#anthropic-原生-messages)。

### Google Gemini 接入

- `gemini_developer` 是独立固定接入，使用官方 Gemini Developer API 与原生 `gemini_generate_content`，不通过 Custom 或其他 SDK 地址发送 Key。Key 使用既有受保护凭据或明确的环境来源；不把地址和协议留给表单覆盖。
- `google_vertex` 使用同一个 `gemini_generate_content`，创建时选择 Google ADC 或 API Key，认证方式不在已存接入内切换。ADC 配置精确项目及位置，SDK 取标准 ADC；配置或模型选择不取令牌，开始采样才初始化，轮内固定身份，SDK 可续期，空闲不保活。SDK 的标准非 metadata HTTP 请求使用宿主实际 URL 路由；实例 metadata 保持官方专用直连、不跳转。ADC 项目路由与 quota header 分离，不在断开时删除操作系统 ADC 或撤销云账号。
- Vertex API Key 是 Cloud Console 标准项目内绑定服务账号的授权 Key。模型走 Vertex 官方全球 publisher 路径并使用敏感 `x-goog-api-key` 请求头，不带 project/location、Bearer 或 Key 查询参数。Key 使用现有受保护凭据或配置内显式环境来源；从不退回 ADC、Gemini Developer 或另一个 Key。更换 Key 保留同一接入 ID，下一轮采用新身份，不复用旧签名。
- Google 接入与其他固定 SDK 共用服务、目录与选型生命周期：保存接入后自动触发后台/异步目录刷新，打开模型管理/选择器时按 24h TTL 后台静默更新，并保留 TUI F5 与桌面「刷新模型」手动入口；打开输入栏下拉或选择模型不发远端请求。目录更新不会改默认或当前选择，也不会发一轮推理来验证每个模型。采用已接受的配置和缓存；同一接入下已有模型及其手填名称、设置与隐藏状态优先。
- Gemini Developer 以现有 Key 分页查询官方 Models API，仅采用返回支持 GenerateContent 的候选。Vertex ADC 使用标准 OAuth 分页查询官方 Google publisher 目录（按所配置区域端点），接受线上返回的有效生成式候选（不按 `gemini-*` 前缀、experimental/private preview阶段隐藏，跨页去重合法 `@版本` 别名，过滤 embedding/tts/live/image 等非对话模型，不再由内置静态列表截断）；它不是项目权限或完整 Model Garden 枚举。匹配指定项目、位置和本地 ADC 来源的结果才能接纳；不可从本地识别的标准链不沿用另一进程的目录资料。Vertex Key 与所有固定 SDK 的次级能力参考统一采用 `models.dev` v2（随包离线快照 + 24h `ETag` 无密钥后台刷新，失败保留旧快照并记录warn，`https://models.dev/experimental/v2.0/api.json?type=chat`，`gzip` 压缩，端点实报与显式否定始终优先于参考快照）。目录发现不等于协议支持；未有明确资料的新成员保持协议能力未知，由原生路由与显式探测验证。不读取、发送用户 Key 或检查项目权限。公共参考下载允许HTTPS间跳转且不降级到HTTP，读取超时60秒，压缩响应上限64MiB、解压JSON上限128MiB；Vertex Key复用同一下载与ETag/304缓存路径。
- 思考档位由 Rust 按所选接入 ID、精确模型 ID 和实际协议/路由解析。真实目录字段及明确否定优先；公共参考是参考、不是账号验证，缺字段为未知。Vertex Key 的公开候选不能成为一次对其他接入的全局能力覆盖。公开数据缓存按所选配置独立、完整刷新并原子发布；失败保留先前有效版本。GUI、TUI 和运行准备使用相同判定；选档被新版撤回时，本次不发送、不替换用户选项，提示重新选择。已经开始的一轮不因目录刷新换档。
- 目录暂时失败保留已保存模型和同范围成功记录，旧范围迟到结果不能覆盖新范围。地区改变后的实际失败仍由所选服务报告。需要手填实际模型 ID 时使用同一配置文件，不在固定 SDK 接入页增加表单。不按模型名称猜测工具、图片或思考能力。
- 第一次普通提问才验证实际可用性；拒绝只投影已知结构原因，不用上游正文解释给用户。断开沿稳定接入 ID 删除本地绑定及其模型和偏好，不清其他接入、历史或共享云凭据。

Vertex Key 的公开目录过滤 deprecated、非文本和合作方模型。

**Evidence**:
- 实现：`src/model_catalog/vertex_catalog.rs` — `fetch`、`fetch_models_dev_vertex`、`parse_models_dev_vertex`；`src/desktop_data/model_setup.rs` — `snapshot`。
- 测试：`src/model_catalog/vertex_catalog.rs` — `vertex_key_catalog_fetches_models_dev_gzip_filters_non_gemini_and_deprecated`、`vertex_oauth_publisher_catalog_paginates_filters_and_keeps_no_partial_error_snapshot`。

### MS-016: ChatGPT账号授权与生产模型接入

管理网络任务在后台运行，生产模型复用原 Agent 与宿主工具。管理交互见[界面契约](../docs/contracts/INTERFACE_CONTRACT.md)。

#### ChatGPT账号接入（SIWC）

- `chatgpt_siwc`是独立接入方式，认证配置只保存`siwc_account.registration`；不把OAuth令牌作为API key或写入配置。账号数据位于所选配置旁`<配置文件>.siwc/`：Windows维持DPAPI；macOS优先Keychain，按统一`CLEW_CREDENTIAL_STORE=auto|keyring|file`策略支持原子0600属主私有文件回退，其他Unix使用该文件后端。配置根可为软链接，凭据和锁文件本身不可为软链接。账号注册与模型设置分别由授权模块和应用管理层拥有；登录不自动选用或设为默认。
- 每个注册保留稳定host ID、已签发client ID及经OIDC验签的账号身份。授权回调核对state/PKCE，交换后验证签名、issuer、audience、nonce与有效期；重登不能替换注册绑定的账号。仅身份授权与可使用共享额度分开表达。登录、取消、重登、断开、Manage usage在空闲管理页进行。
- 初次登录只读取当前代数，成功接纳才原子递增；浏览器打开前的失败或取消不改变原账号记录。只有已签发client、身份已验证且仍与本配置中接入绑定的注册才进入已有接入的账号列表；仍绑定但需要授权的注册可重登，已由用户断开的接入不出现在列表中。编号与账号身份明确区分。授权HTTP拒绝保留状态码，不把打开浏览器之前的网络/代理失败笼统称为账号不可用。
- 每次目录/模型请求从同一账号连接取得有效令牌。跨进程锁串行轮换并原子保存；取消请求等待不取消已经进行的轮换保存。网络、HTTP临时错误及非JSON结果保留连接供下次请求重试；明确永久拒绝或身份非法才要求重登。新轮换refresh token先持久化，ID token尚待JWKS核验时不发布access token，恢复后先完成核验；若待验ID已过期但签名和账号绑定无误，旧access仍不发布，使用持久化refresh取得新access；续期若按协议省略ID，则复用已确认的身份绑定并完成待验状态，若提供新ID仍须核验；续期失败不清除待验标记，时间暂不满足也不清除已轮换refresh；缺省refresh token保留旧值（RFC6749）。旧RefreshUncertain记录可恢复重试。保存失败明确报告而不发布新access token。Clew「断开」移除本地接入绑定，不删除共享注册令牌也不声称远端撤销；服务方授权管理另由Manage usage处理。会话冻结注册、模型与策略，令牌轮换不改变缓存或历史身份。scope按无序集合比较；JWKS短缓存5分钟，kid未命中重拉一次；nbf/iat容差180秒、exp容差60秒，access提前300秒按需刷新并尊重earliest_refresh_at。落盘未知字段兼容，单个损坏记录跳过并警告；账号清单显式动作刷新，外部变更最多60秒轮询，不再每2秒解密全盘。
- 目录读取账号实际`models`，只列`visibility=list`，保留服务顺序，以`display_name`展示、`slug`请求。不根据Pro套餐或静态模型名增加成员；实际档位优先，缺失时只保留服务默认和未知标识，不制造关闭思考开关。新profile采用Responses/ServiceDefault，既有预算和当前选择不自动迁移。
- 原生模型请求与响应接受遵循[SIWC 原生协议](model-protocols.md#siwc-原生协议)。
- 共享额度已用尽是稳定失败并提供Manage usage，不按一般429自动重试；额度服务暂不可用可按现有有界策略重试。只投影安全错误事实，不透传服务正文、令牌或授权URL到日志。
- 本地压缩读取完整合法History并生成摘要，在工具结果已收口后提交显式新上下文checkpoint，在原Turn继续；旧事实不删除、工具不重放。远端原生压缩见[延期事项](../docs/DEFERRED.md)；持久边界归[PERSISTENCE_CONTRACT](../docs/contracts/PERSISTENCE_CONTRACT.md)。真实OAuth、账号目录及模型体验由操作者验收。

### MS-019: 模型用量与缓存命中观测

`TokenUsage` 的字段、缺报和明确零值、各协议的解析优先级见[用量计量与缓存写](model-protocols.md#用量计量与缓存写)。同一根对话的压缩请求沿用该协议的[缓存亲和规则](model-protocols.md#提示缓存亲和)。

#### 模型用量计量

`/usage` 使用统一公式：`uncachedInput = provider input - cacheRead - cacheWrite`（下限 0），`billedInput = uncachedInput + cacheRead + cacheWrite`，缓存命中率 `= cacheRead / billedInput`，显示一位小数并注明分母为计费输入。缺失 cacheWrite 按 0 参与计费输入且不显示缓存写字段；缺失 cacheRead 显示“未报告”，不当作零命中；缓存合计大于供应方输入时显示“数据异常”。会话行聚合主线程普通请求实际报告的用量与轮前缩窗实际报告的旧模型摘要用量；同模型自动/手动压缩的用量在持久记录中单列，不纳入现有缓存命中分母；压缩摘要进入后续上下文；子 Agent 用量独立且不并入；上次请求行是诊断，不代表会话指标。

每次实际报告用量的普通模型请求产生一次低频率 `ModelUsageMeasured` Trace；独立于自然完成、响应规范化与调用准入，失败终态和重试尝试已报告的用量各自记一次，缺报不推测。自动/手动摘要按实际回报单列，即使候选不采纳；轮前缩窗用量仍单列旧模型，不冒充新模型 Step。压后首个已计量的普通请求关联检查点；若先收到无用量的可接受响应，则明确未报。计量先以独立Thread元数据持久化，再发布当前进程的低频观察；Trace不重放，也不进入模型可见History。恢复同一Thread从完整记录恢复累计与最近实际模型；压缩不清零，旧对话缺计量部分明确标记不完整。

Desktop 用量面板在本对话累计与最近请求中分别显示缓存命中率，分母沿用已有计费输入；未报告显示“未报告”，零输入显示“—”，缓存合计超过计费输入显示“数据异常”。十进制用量字符串用大整数计算，一位小数舍入不丢失 u64 精度；不新增用量请求或模型调用。

TUI `/usage` 与 Desktop 用量面板另展示最近 32 个主线程普通已计量请求（TUI 旧到新，Desktop 最新在首行）的命中率、缓存读写和计费输入；缩窗摘要不混入趋势，原累计及最近请求公式不变。窗口只限制投影视图，不裁剪持久记录或累计。前缀观测比较上一普通样本的规则/系统、工具、技能、模型/路由/协议、压缩检查点摘要，以结构化标签说明变化；无旧摘要显示暂无对照，不把首轮/压缩后未命中当错误，也不声称变化已证明缓存未命中原因。

最近普通请求的规则/系统、工具定义、图片/附件、历史四类 token 占用和比例是客户端近似估算，不是服务端 tokenizer，不参与计量或准入。无字段旧记录显示暂无，部分缺失的可选诊断不阻断有效 Thread/用量加载。只持久化摘要/类别/数字，不存敏感正文；两端显示无摘要。具体分类、窗口与估算残余误差见[上下文与缓存用量指南](../docs/guides/context-usage.md)。

自动化回归覆盖三类 wire 解析、缓存写缺失/零/畸形、Agent 接受/失败/重试与压缩语义、主线程与子 Agent 隔离，以及 TUI 三语用量渲染。Desktop 实际面板的累计/最近命中率、未报告、零值、异常、大整数和舍入由 `desktop/test/e2e/usage-panel-headless-check.mjs` 覆盖。

持久化与恢复见[请求用量持久化](../docs/contracts/PERSISTENCE_CONTRACT.md#请求用量持久化)。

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
- 用户已报告MiMo自定义测试通过，并确认共存及首项调整验收通过；此前MiMo Token Plan SDK工具与同Thread回切真实通过，严格391问答样本未通过。MiMo API SDK 和 DeepSeek SDK 的真实生成仍未验收；思考云端样本以人工测试记录为准，满窗口质量未完成。
- Google Vertex AI 的动态 ADC Publisher 目录拉取、API Key 经 `models.dev` 动态目录拉取、Desktop/TUI 24h TTL 静默刷新及桌面服务模态弹窗当前仅具本机回环/单元回归证据，真实 Google Cloud 线上调用与 Windows 桌面实机 GUI 交互仍待验证。

- Anthropic SDK 和 Custom Messages 已有合成凭据与回环验证，真实 Anthropic 账号与 Windows 终端及桌面端尚未验证。
- DeepSeek 和 MiMo Responses 已有本地 HTTP/SSE 与状态夹具，真实服务体验待验证。OpenCode Go 的订阅权限、区域和网关翻译效果，以及 Kimi、GLM、MiniMax 标准 API 的真实端点体验，仍需操作者确认。

运行步骤见[人工测试流程](../docs/guides/model-service-testing.md)，结束的真实样本见验收归档，进度只看STATUS。
