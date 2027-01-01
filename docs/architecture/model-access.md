# Model access architecture

本文说明应用层模型配置、认证、选择与目录资料的所有权；整体依赖见[架构总览](ARCHITECTURE.md)，行为约束见[模型接入规则](../../capabilities/model-services.md#行为规则)。协议状态与请求投影见[模型协议架构](model-protocols.md)。

## Configuration and credentials

应用层`app_config`拥有可序列化服务/profile文档、选择与校验；`config_store`拥有唯一选定文件的读取版本、跨实例写锁、提交和备份恢复。`credentials`是认证存取边界，Windows实现直接复用Credential Manager；环境来源与本机引用独立，不定义厂商流程。新密钥提交由配置所有者协调，失败仅清理新引用，不覆盖旧密钥。配置所有者不持有Agent或Thread，界面通过应用命令编辑同一文档。

`config_store`在配置提交和恢复的真实失败点生成`ConfigStoreError`，保持原锁、版本、备份与凭据回滚顺序，附加清理失败标记。`model_management`将其映射为`ManagementError`；共享确认以独立variant表达本次提交被确认前置条件拒绝，其他失败携带可信类别与安全消息，不用字符串反推类型。Provider及文件页按各自操作追加修复提示，Provider用草稿revision管理保存失败的展示优先级和页内反馈滚动。`provider_configuration::Form`统一登记实际编辑，同步清除共享确认并推进revision；影响模型计算与配置版本检查仍归管理owner。只读load/path及可重建资料边界按需保留原String接口，不为形式统一重写全部存储层。

账号授权仍由`src/siwc_auth.rs`拥有OAuth/OIDC、注册身份、平台保护记录和串行轮换（Windows DPAPI，macOS/Unix复用protected_store）；应用`siwc_management`拥有异步账号任务与低敏感UI投影，`model_management`接纳配置绑定和目录资料。配置只传注册引用，运行快照冻结账号绑定但不冻结短期access token；网络不放入渲染循环。

## Selection, presentation and probes

`model_management`拥有配置命令、文件接受状态、表单版本检查和服务影响校验；`SaveProvider`通过内部保存事务提交配置与凭据，SDK目录的后台取得与缺失profile补齐由该owner完成，不依赖弹窗存活。当前选择字段仅是组合入口发布的投影。`tui/model_selector`拥有日常搜索、分组、模型/思考选择及版本化候选；`tui/provider_configuration`拥有SDK/Custom分类入口、精简表单、数字默认提示、草稿测试按钮与保存关闭，并定义自己的页面动作。`tui/model_management`仅协调互斥的选择与配置视图，不持有旧管理列表、参数表单或跨入口返回状态；配置文件修复子页拥有打开、重载、恢复、新建的导航、确认与滚动，返回时保留原Provider草稿。旧服务向导和高级参数界面退役，设置文件的高级语义保留。页面调用应用命令，不直接写文件或调用凭据设施。选择与配置各自关闭回对话，普通保存不释放Session；缺配置或坏配置可用独立于Agent的修复界面。模型应用由组合入口处理，历史与共享执行域仍由既有所有者拥有。

`model_runtime`拥有当前选择、冻结`ModelSnapshot`、同Thread候选装配及失败回退；`SessionFactory`复用Thread恢复并注入原工具执行域。快照携带`ProductionModelConfig`及一次解析的认证，克隆给主推理与压缩实例，整个Turn保持同一快照；每次新Turn前应用层turn_model按选定文件与原profile重新解析认证。核心Agent的PreparedTurn准备入口同批更新模型、压缩器、容量/时限及用量身份，不替换工具/历史/权限；准备失败不采样旧模型。恢复失败保留研究身份。管理层持有当前选择投影，不另持活跃Agent。

历史准入由model产生`ModelErrorReason`，装配层以`SessionPreparationError`保留安全原因码，不把原始模型诊断交给界面。`ModelSelectionError`表达候选拒绝、恢复成功或双重失败，经过组合入口与TUI选择反馈保持类型，显示时才转换为文案；错误类型不另建模型切换状态机。

`app_config::ModelPresentation`以独立名称与typed思考策略表达界面投影；root/manager发布真实当前实例投影，TUI不拆身份字符串。顶部容量继续来自现有ContextGauge，名称与思考策略放状态条右侧。F3诊断身份及观察控件已退役，不新增替代入口。

`model_probe`提供正式生产模型的固定问题探针；当前配置入口仅使用Custom草稿测试，不绑定仓库或持久化研究Thread，取消与Turn结束复用Agent。`model_management`持有草稿验证任务及进程内结果，`ProbeProvider`携带草稿revision，核对文件版本与认证快照；新key只在内存中准备模型，不提前写凭据。界面修改或取消使草稿结果失效，不将测试状态写入配置或改变当前模型。旧已保存profile的测试任务、结果投影和高级能力刷新入口退役，思考选项仍依据有效配置与SDK目录元数据派生。

## Transport policy and safe diagnostics

`src/http_client.rs`拥有公共HTTP代理配置，所有生产授权/模型/目录客户端使用同一构造入口；Windows系统设置和环境变量只在客户端创建时读取，不写进模型配置或注册记录。路由保留系统/环境来源，使绕过规则不跨来源误用；标准NO_PROXY解析复用已有底层网络库的公共matcher，业务模块不各自实现代理策略。

`model/failure_facts`表达有界HTTP状态和稳定transport类别，适配器将其附在现有`ModelError`；Agent保留至实时`TurnError`，不改变kind/reason、重试或持久失败事实。应用层`access_diagnostics`仅根据这些安全事实、操作类型及已确认官方接入作用域生成提示，不保存raw endpoint/body/message；SDK覆盖地址与Custom使用通用语义。TUI作用域由真实运行模型发布，草稿探针由冻结snapshot取得，目录由冻结CatalogScope取得，不从identity或模型名字猜厂商。页面只呈现提示，配置事务、模型资料补全和自动修复不归此模块。

## Catalog, budgets and remembered preferences

`model_catalog`拥有无需完整profile的目录请求与严格rich/id-only解析；`models_dev` 持有和刷新公共参考，`model_capabilities::effective_reasoning` 消费所选配置快照与同范围实际目录，统一计算桌面/TUI 选项和运行准备采用的 effort 档位。计算绑定所选配置、接入和实际 route，同范围实际目录优先、公共参考只按适用范围补缺；Google `thinkingConfig` 在准备时确定，适配器验证与编码而不另维护型号白名单；管理层按接入类型、端点、模型、协议与认证快照缓存并拒绝过期结果，界面显示来源，不把SDK枚举当作厂商能力。目录与工作偏好由管理owner持有，`model_memory`维持内存聚合及带盐SHA256作用域指纹，不持有明文认证。磁盘state独占salt、preferences和last_selection，cache只存catalogs；旧model-memory不读取或转换。`config_store`以load/save_model_state和load/save_model_cache分别比较文件版本，复用配置锁、来源及路径保护，不把cache当设置或Thread事实。缓存坏/缺失不改state，state失去身份基础时不采用旧cache；目录刷新仅在state尚未持久化或变化时先保存state。只有root选择成功分支用实际冻结快照提交偏好，last与偏好同批提交；普通current投影发布不写。托管启动按显式profile、显式默认、最后有效工作profile的顺序，恢复模型有效偏好；文件原reasoning更新使旧偏好失效。存储失败提示并降级，不改启动默认；跨文件部分提交和Custom清理重试归管理owner，目录不持有Agent或研究Thread。

`model_metadata`拥有字段级三态证据及当前文本Agent适用性投影：实际资料留在目录，精确官方SDK端点/ID的资料只补缺，来源带URL和核对日期，不制造发现成员或账号权限。管理层用投影决定是否补缺工作profile以及拒绝新候选；当前运行实例仍归运行owner，不因资料变化强停。`model_budget`拥有服务容量资料投影、新profile初始预算及auto/manual预算同步计算；管理层协调同作用域资料、配置事务和F6明确采用。上限不直接写成输出请求预算，旧配置缺省manual，已采用auto的窗口/阈值按可靠资料同步；下一Turn自动采用新预算，活动Turn不变；Enter仍可明确选择模型。选择器只呈现预算/上限和各自来源，保留原三字段详情及错误优先级。

目录资料更新时间由管理owner在成功接受同作用域快照时生成，`model_memory::Catalog`以可缺失字段持久化，界面仅呈现相对时间；旧cache不补造时刻。目录完成任务在同一owned队列中接受，只有成功补profile事务可返回自己的前后版本，传播到同原版本的未完成任务；外部重载与凭据/端点变化不能产生这种推进。选择器决定SDK刷新目标，获取任务不依赖弹窗存活，同服务被新配置取代时取消旧任务。

`model_catalog`拥有身份失败与字段问题的区分、有界`CatalogField`/`FieldIssueKind`及alias、模态、展示名校验；`model_capabilities`拥有partial effort的档位/默认校验。实际问题附在目录并缓存，损坏字段只阻断对应官网补缺；`model_metadata`派生实际与精确官网参考的差异，复用单一effort参考，不把差异写回实际资料。管理层保护旧profile，只跳过不可初始化成员；选择器逐项呈现问题及目录时间，不持有另一份模型资料或业务配置。

## Model facts and application policy

`src/model_facts.rs` 集中目录记录、字段问题、三态资料与思考档位等共同数据定义，不依赖其他应用模块。目录解析、能力判定和预算计算消费这些定义；资料投影可调用预算计算，预算不依赖目录解析或资料投影。原 `model_catalog`、`model_metadata`、`model_capabilities` 类型路径通过 re-export 兼容，serde 字段及默认行为不变。

`model_management::apply_debug_model` 拥有 debug profile 的模型选择与输出上限策略，CLI 组合入口导入调用；应用服务不再反向引用 main 的策略函数。此归属不改变配置生命周期、接入身份或凭据管理。

## Lifecycle management and Turn preparation

Provider 命令拥有接入及关联模型的一次性断开、SDK 换密钥和服务级 visible；不建立停用/启用或使用者查询。管理层负责版本化确认、事务与sidecar精确清理，UI只发命令。system credential物理删除不归单个service移除。

`turn_model::TurnModelSource`拥有原profile绑定、文件原reasoning与工作策略、每轮文件/认证读取及低敏感错误；`TurnModelState`向主界面与标题发布本轮实际快照。`SessionFactory::bind_turn_model`在主/子方装配后安装准备闭包；`Agent::run_turn_input`是主方、初始子方、collaboration新轮的唯一执行边界，入队/内部Step不刷新。无变化可复用模型，但每轮仍解析认证值；有变化清token anchor并更新当轮参数。共享执行域、Thread与历史由原owner持有。无效最新文件不得借last-good运行新轮。

审批Session的turn_reviewer只更新自身模型并清自身批准缓存，不推进共享broker策略版本或取消其他Session pending；首轮也安装自己的reviewer。共享broker被复用后重新绑定准备闭包到实际审批Session，避免更新已经替换的旧session。
