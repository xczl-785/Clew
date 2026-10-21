# 模型接入阶段：验收与历史证据快照

截止日期：2026-10-10。本文仅用于追溯，不决定当前动作、功能支持或门禁。
当前工作和剩余项见[STATUS](../STATUS.md)，稳定规则见[模型服务契约](../contracts/MODEL_SERVICE_CONTRACT.md)，操作见[人工测试流程](../guides/model-service-testing.md)。

模型接入主线已完成：SDK/Custom共存、Chat/Responses文本工具接入、DeepSeek/MiMo兼容Chat思考续接、选择/配置分离、目录发现、跨重启记忆、最后工作模型恢复及单行顶部布局。最后产品提交为`7db041e`，此前记忆为`e3670c2`，选择/配置改造为`9a4e210`，思考续接为`84f3e15`；用户已验收。具体短样本不证明全部厂商、满窗口或所有协议思考兼容。

## 历史状态原文

以下从整理前STATUS迁入，除相对链接重定位外保留原文。多次出现的“当前”“下一步”“未提交”描述记录当时的阶段，不覆盖截止时的验收。原文中的Deferred未因归档而关闭，仍有效的启动条件保留在当前STATUS。

# Current Status

## 文档职责与边界

本文是 CodebaseAgent **当前工作状态、唯一推荐动作、启动门禁与开放决定**的唯一入口，供学习者和接手 Agent 判断“现在是否应开工，以及应做什么”。

本文只保留三类主题：

- **Active**：已经明确启动、具备退出条件的单一当前切片；
- **Deferred**：现在不做、但有明确启动条件的候选；
- **Closed**：近期完成结论及其权威证据入口。

以下内容不属于本文：

- 长期目标、非目标与产品边界：见 [MISSION](../MISSION.md)；
- 稳定行为语义：见 [BEHAVIOR_CONTRACT](../contracts/BEHAVIOR_CONTRACT.md)；
- 模块责任与依赖方向：见 [ARCHITECTURE](../architecture/ARCHITECTURE.md)；
- 未来实践主题与学习顺序：见 [PRACTICE_PLAN](../PRACTICE_PLAN.md)；
- 当前已实现能力及回归影响面：见 [Capability Index](../capabilities/README.md)；
- 已结束阶段的过程、详细验证和历史设计：见 [Archive](README.md)。

状态变化时更新本文；实现细节不得以完成流水的形式持续堆积在这里。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `model-startup-and-header / accepted` |
| Active | 无实施切片；启动恢复、精简模型显示与单行顶部布局已获验收 |
| Recommended action | 提交推送已验收修改，按模型接入剩余项选择下一切片 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 界面与文件共用一份应用配置，保存/测试/使用/默认分离，更新与失败可恢复；最终返回DeepSeek/MiMo自定义试用 |
| Exit condition | 本切片focused、全套及本机构建已通过；用户实际重启交互验收另记 |
| Open decision | 用户已接受交互提案并授权连续实施；主Agent仅末尾轻量复核。自动发现按端点能力区分，不假设SDK元数据完整，不强制Custom手填；不扩展Responses思考、其他厂商SDK或满窗口质量 |

## Active

2026-10-10，用户确认启动与顶部单行调整验收通过并授权提交推送。当前没有实施任务；后续只考虑下方模型接入相关项，不把长上下文或压缩质量列为接入前置。

2026-10-10，用户进一步要求顶部不再分两行：左侧工程名称、中间容量、右侧观察控制同一行，窄屏缩短不换行。局部修改已完成，TUI回归85通过/1视觉导出忽略，视觉导出单独通过；fmt、all-target Clippy与build通过。已用最新单元格JSON重新生成PNG，独立核对ordinary/header-short通过；本轮未重复全套，沿用启动修正的362项基线，debug程序11:14:55更新。

当前无待实施项。启动恢复按显式profile→显式默认→有效last，last与成功思考偏好同批提交；失败/取消/current发布不写。顶部容量、右侧独立名称/思考与观察控件坐标已完成。全套`cargo test --locked --quiet`362通过、5显式忽略、0失败（lib47/bin181/integration134）；启动focused1通过、TUI117通过/2视觉导出忽略，既有视觉导出单独通过。fmt、all-target Clippy `-D warnings`、build通过，debug程序2026-10-10 11:00:12更新。主Agent一次独立UI轻核对ordinary/narrow通过，无新增问题；最小终端尺寸仍12×9。

主Agent已按用户授权清空默认config.json、.bak及.model-memory.json，凭据/Thread未动。本轮技术验证无云API调用；用户后续验收通过不扩大具体厂商API样本覆盖。UI证据由`export_reference_renderings`复用TestBackend生成，位于`tmp/interaction-reference/startup-header/`；操作与稳定契约已同步。

### 已接受范围与诊断

2026-10-10，记忆技术基线已按用户要求提交推送`e3670c2`。用户截图报告重启未选模型、底部工作模型身份冗余，要求模型仅显示名称与思考等级并移到右侧，原上下文容量移到最顶部，排查后清空本机配置重配。非敏感字段检查与不存在profile的离线校验确认：配置结构有效，default_profile为null，启动selection仅查显式/default；不是思考字段使配置不能解析。实际远端模型ID可调用性未测试。

已授权修正：成功选择后记忆最后工作模型，不改显式启动默认；启动按--profile→显式默认→最后有效工作模型恢复，最后模型失效/被删除不任选他家服务。继续使用有效思考偏好。布局仅移动和精简身份：右侧名称+思考，顶部容量，保留观察控制、草稿/取消与窄屏保护，不展开整页重设计。主Agent在诊断后清空默认用户配置及其备份/模型记忆以供用户重配，不删除凭据或Thread。单独实施代理完成代码/测试/文档，主Agent一次轻量核对和UI布局证据检查；不调用云API，新修正不自动提交推送。

当前无待实施项。跨重启接入记忆已完成：成功选择才保存，重启恢复同模型有效思考偏好与目录；配置默认profile和原reasoning不改。文件显式改reasoning、模型/稳定ID/端点/backend/认证或配置来源变化不沿用旧偏好；展示改名保留同一身份。资料存于所选配置旁的`<配置文件>.model-memory.json`，随机盐/SHA256作用域，不含明文认证；损坏/写失败安全提示且不破坏模型或设置。未知或无效偏好降级为文件设置；独立验证结果仍不持久。

证据：memory focused3通过；全项目`cargo test --locked --quiet`360通过、5显式忽略、0失败（lib47/bin179/integration134）。收束时文件原reasoning作用域反例红→绿后，bin全量179通过/5忽略；fmt、all-target Clippy `-D warnings`、build通过。主Agent轻量核对作用域、文档与离线配置路径冒烟通过，debug程序更新于16:50。本轮只用fake凭据/临时目录，不调用用户API，不改真实配置/凭据/会话，不提交推送。下一步是用户重启试用；不重开更大接入专题。

### 已接受范围

用户已批准先推进模型接入相关项，当前切片为跨重启记忆：成功使用模型后记住各模型思考选择，不因取消/失败更新，不改变启动默认；重启后恢复已获取模型目录，打开选择器无需等待联网，明确刷新失败保留缓存。缓存按配置来源、接入标识、端点、类型与凭据作用域隔离，变更后失效，删除/变更模型不沿用错误偏好；缓存不得落明文凭据，不进入绑定只读仓库，损坏/写入失败不破坏可用模型或配置。界面与文件仍共用配置所有者，缓存仅是可重建资料，不成为第二套权威配置。本轮可顺手修复直接相关的小缺口，不扩大到新厂商SDK、Responses思考、长上下文或压缩质量；不调用用户云API、不修改真实用户配置/凭据/会话、不提交推送。既有委派继续：单独实施代理，主Agent末尾极轻量核对，必要focused与最后一次全套/fmt/Clippy/build，文档同步实际结果。

## Closed：交互切片

2026-10-09，用户确认本轮通过并授权提交推送，三个连续切片验收关闭：日常选择器、独立接入向导、无需完整profile的目录发现与容量补全。全套`cargo test --locked --quiet`356通过、5显式忽略、0失败（lib47、bin175、integration134）；TUI focused115通过/2视觉导出忽略，目录focused3通过，管理focused30通过/1视觉导出忽略。fmt、all-targets Clippy `-D warnings`、build通过。技术验证仅使用确定性本机mock，未调用用户云API、未改真实配置/凭据/会话。主Agent一次轻量核对补齐同名接入按稳定标识分组，随后选择器3项通过，fmt/Clippy/build通过（未重复全套）；debug程序更新于15:49。文档链接、diff与离线配置路径冒烟通过。目录缓存与工作思考偏好仅在本进程持有；未知容量手动补全。用户整体验收不扩大具体厂商目录/生成样本的技术覆盖范围。

### 已完成范围

2026-10-09，用户批准以下计划，实施交给单独子代理，三个切片连续完成；主Agent末尾做一次轻量核对与必要补全。实施阶段未改变真实用户配置/凭据/会话，不为旧界面维持兼容分支；用户验收后授权提交推送。

1. **日常选择闭环**：`/models`和F4进入按用户接入名称分组的选择列表，搜索/当前标记及身份区分；选择模型后选择实际可用思考选项，无能力时跳过，Enter使用并直接回对话，普通切换不另弹确认。Esc逐级返回，最终选择前原模型不变，保留草稿和阅读位置；每模型记忆思考偏好，不改变启动默认。新对话沿用当前工作模型，恢复旧对话不自动更换模型；历史不兼容在流程内提供返回或明确新对话使用。
2. **接入配置闭环**：独立`/configure`按接入管理，新增为接入方式→名称/凭据/地址→获取模型→确认可选模型→完成；支持已有接入编辑、测试、刷新、删除及设置启动默认，必要高级参数保留。配置完成列表立即同步，可回原选择流程；缺凭据、空列表等提供可执行修复入口。
3. **发现与补全**：SDK与Custom按端点能力获取目录和可获得的effort/context/output资料；提供标明来源的官方回退和手动模型/必需字段补全，未知不伪造。无需先保存完整模型才能发现；缓存使日常列表无联网等待，显式刷新失败保留旧资料，失效目录不直接删除用户配置。保持同一文件/凭据所有者，凭据或端点变化拒绝旧缓存及迟到结果；已配置、缺凭据、发现成功和真实测试成功分开显示。

保护既有Thread事实、思考原子续接、只读工具执行域、取消与失败回退；目录发现不是生成成功证明。不改SDK版本、不引入新的厂商集成或框架。针对各切片跑必要测试，最后一次全套/fmt/Clippy/build与文档收束，避免中途重复全量验证。外部校准证据：[OpenCode接入](https://opencode.ai/docs/providers/)、[DeepSeek目录](https://api-docs.deepseek.com/api/list-models/)、[MiMo目录](https://mimo.mi.com/docs/en-US/api/model/list-models)、[兼容服务目录反例](https://openrouter.ai/docs/api/api-reference/models/get-models)。

## Closed：思考控制基线

思考控制基线已提交并推送`84f3e15`；以下保留其技术证据，不代表新交互已实现。

用户随后授权落地[思考控制专项校准](model-access/reasoning-controls-calibration.md)。本轮按明确能力开放DeepSeek真实档位和MiMo启停，自定义Chat需明确映射与能力声明；按backend/端点/模型/协议获取元数据，缺失/失败不变成“不支持”。推理状态是助手响应的持久事实，先完成原子保存、回传、工具多轮与恢复，仍不向低敏感Trace输出正文。主推理/压缩/独立测试沿用冻结模型策略，不增加第二套配置所有者。Responses开启保持拒绝，直到其opaque状态独立实现；不启动满窗口质量或其他厂商接入。继续由子代理实施、主Agent轻量复核与文档收束，不提交推送。

2026-10-09，本轮全套测试349通过、5显式忽略、0失败（lib47、bin168、integration134）。MiMo Token Plan思考工具往返及同方言custom恢复通过，实际3次生成请求、9.07秒，用户配置字节不变，原凭据与会话未修改。DeepSeek测试未取得可用凭据，未发/models请求，来源保留官方声明；MiMo API与DeepSeek真实生成不在本轮证据中。fmt、all-targets Clippy（-D warnings）及build通过；本机debug程序更新于14:04，配置路径离线冒烟、文档链接与diff检查通过。技术实现完成，用户交互验收待进行。

2026-10-09，用户明确先调研思考开启、档位划分与获取，使用external-calibration。已核对DeepSeek/MiMo官方接口、SDK0.6.5、Claude/Gemini反例及OpenCode配置方式；结论与未知项归[思考控制专项校准](model-access/reasoning-controls-calibration.md)。DeepSeek声明可由模型元数据获取档位；MiMo当前Responses多种effort仅对应同一开启行为，不能伪造分档；SDK枚举不是能力发现结果。该调研阶段未调用用户模型API或改变源码/配置；其后用户已授权上方Active中的Chat实施，不再以调研阶段的关闭限制判断当前能力。

2026-10-09，用户确认本轮验证通过，授权提交并推送。SDK/自定义共存、MiMo API/Token Plan独立接入、接入方式首项与初始焦点调整验收关闭。后续仍在同一接入专题内优化，范围与当前缺口见[方案第12节](model-access/model-service-management.md)，本次只记录计划，不实现思考开启或其他新能力。用户整体验收不扩大此前逐项云端样本的技术证明范围。

2026-10-09，用户授权的SDK/自定义共存与切换技术实现完成，MiMo API与Token Plan按最新指令分开接入。四类backend共用配置、凭据、列表、独立测试与同Thread切换，主推理和压缩使用冻结ProductionModelConfig；genai保持0.6.5，SDK真实经厂商客户端并校验完整JSON，自定义保持原Chat/Responses路径。旧CLI/迁移不恢复，现有用户MiMo自定义配置及凭据未修改。本轮由实施subagent落地、主Agent轻量复核并同步文档。

SDK共存基线证据：`cargo test --locked --quiet`全套336通过、3显式忽略、0失败（lib39、bin163、integration134；忽略项为2个视觉导出及1个单独运行的真实云端样本）。fmt、all-targets Clippy `-D warnings`、build通过。随后按用户要求将接入方式移至表单首项并取得初始焦点，显示与Tab/↑↓/Pg导航共用顺序，F6保留基本字段焦点；相关TUI107通过、2视觉导出忽略，fmt与build通过，本机debug exe更新于2026-10-09 11:18。SDK确定性wire覆盖三类型、认证、终态、完整多工具、History身份及压缩；同Thread回切/失败恢复、基础表单类型选择和MiMo互换凭据保护通过。主Agent完成程序配置路径冒烟及文档链接/diff检查。

MiMo真实样本共约7个短请求：初始API端点不接受Token Plan凭据；改用原Token Plan端点后SDK工具及SDK→custom→SDK同Thread三个Session通过，用户配置字节不变；严格“全文等于391”的问答样本未满足预期，保留失败。API无适用凭据，不宣称真实验收；不再追加云请求。具体操作及证据归[人工测试流程](../guides/model-service-testing.md)，持续能力归[模型服务能力](../capabilities/model-services.md)。以下2026-10-08记录为已提交管理基线。

2026-10-08，[模型服务管理目标方案](model-access/model-service-management.md)四切片技术实现完成，按用户指定由独立subagent实施、主Agent复核。用户已授权提交并推送本轮变更，随后自行进行真实API测试；实现验证未调用云端模型。配置/凭据事务、界面管理修复、文件接受与确认应用、同Thread失败回退及独立验证均已接线。当前能力与持续回归归[模型服务能力](../capabilities/model-services.md)，实际操作归[人工测试流程](../guides/model-service-testing.md)。

最终证据：`cargo test --locked --quiet`全套327通过、2视觉导出忽略、0失败（lib36、bin157、integration134）；`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo build --locked`通过。独立验证覆盖本机真实SSE问答/工具、取消/期限、配置与凭据过期及迟到成功不接受；不绑定研究仓库或持久化Thread。主Agent完成配置路径exe冒烟、文档链接与diff检查。本机debug程序已更新于17:22，真实API效果和终端手感未代替用户验收。

按用户不需兼容的决定，旧provider/model/env-file参数、配置导入、DeepSeek包装/export及dotenv已删除；诊断能力由通用`model_token_calibration`和`model_compaction_quality`继承。新配置的备份恢复仍保留。模型循环、只读访问、历史事实、共享工具执行域与既有双协议边界未被管理功能接管；Responses仍只支持关闭思考。

上一专题双协议接入的技术证据如下，作为继承基线，不代表管理方案已实现。

阶段3结果：Responses协议显式贯穿入口、模型选择与主推理/压缩；完整completed output决定结果，增量矛盾、缺终态及不支持的推理状态失败。全套回归（lib39、bin119通过/1忽略及集成测试）、Clippy/fmt/build、独立只读复核通过。真实Strata Responses工具闭环completed；同一持久Thread在Chat→Responses→Chat间正确保留工具历史和测试标记。技术实现完成，尚未代替用户体验验收。

前两阶段已提交并推送：通用Chat接入`f0c8575`，空闲模型菜单及同Thread回切`a390594`。配置能力、容量与SDK缺陷修复见[模型服务能力](../capabilities/model-services.md)；真实样本和各阶段证据见[人工测试流程](../guides/model-service-testing.md)。

用户已接受渐进方案并授权subagent实施、主Agent轻量复核及真实Strata接入测试。先通用Chat闭环，再模型选择体验，最后Responses；每阶段维护独立结果和验证，不改变核心循环、只读与历史事实边界。设计依据见[目标架构及工作量评估](model-access/model-service-integration.md)，人工操作和真实验证由[本地模型测试流程](../guides/model-service-testing.md)承接。用户负责体验与验收，Agent负责技术设计及验证。

0005 的整组验收已由用户确认通过，包含合并的 0004 TUI 验收；证据见 [0005 收束记录](2026-09-29-practice-0005-closure.md)。UI独立任务的交付状态继续由其任务目录管理，不在本文复制。

### 新 thread 接手边界

- 用户已转入可配置模型服务专题并授权实现及真实本地联调；subagent是本次分工，不自动开展多Agent Harness功能或其他主线实验。
- 接手时先获取具体交互场景及期望行为，再定位 [界面契约](../contracts/INTERFACE_CONTRACT.md) 与 [CLI/TUI 能力](../capabilities/cli-views.md)。若涉及调度、取消或恢复，继续按行为契约总入口定位其唯一规则。
- 调度参数属于应用内部机制，不恢复为命令行开关；模型刷新不得重建工具执行域或改变调度参数的重启生效规则。旧来源不迁移，所有服务统一按新配置管理。
- Agent负责逻辑测试及本次已授权的Strata真实联调，用户负责最终人工验收；本地真实调用不替代确定性契约测试，也不默认授权调用其他云端模型。
- 已确认的并发顺序、取消后执行资源所有权、持久恢复与只读边界继续有效；交互优化不默认授权改变这些语义。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 接入功能细化与优化

当前接入主线、Chat思考与三个交互切片均已完成；不重做管理系统。早期优化范围见[方案第12节](model-access/model-service-management.md)，该节是历史快照，剩余项以本节为准：

| 剩余项 | 当前边界与启动条件 |
| --- | --- |
| 模型发现与能力补全 | 已采用目录提供的context/output/effort并标来源，缺项手填；常用接入的官方容量回退资料及缺字段引导仍可完善。出现明确服务/模型缺字段场景时补足，不猜未知容量，不混入压缩阈值调优 |
| 接入错误反馈与修复 | 目前已有错误显示与配置入口；认证失败、地址/模型不存在、额度限制与能力不支持的操作提示可按实际问题细化，避免用户把某个模型调用失败理解为整份配置失效 |
| 其他协议/厂商思考 | 当前仅DeepSeek/MiMo兼容Chat，Responses仍关闭；签名、加密状态及其他厂商预算未做。用户实际需要相应服务时逐项开启，不是当前Chat未完成 |
| 真实服务与反馈覆盖 | MiMo Token Plan已有思考工具/恢复短样本；DeepSeek真实目录/生成及MiMo API生成未取得专项技术证据，满窗口另计。实际使用暴露目录字段差异、验证诊断或窄屏问题时按具体场景补足；本轮用户通过不推定每家均已测试 |

跨重启思考偏好、目录缓存与无默认时恢复最后成功模型均已完成；最近使用排序/收藏属于可选体验增强，不是已批准未完成项。满窗口质量、摘要压缩保真及压缩阈值调优已按用户要求排除出当前接入范围，未来选择长上下文专题时再讨论。

迭代中调整的方向：SDK专项与Custom并存，MiMo API/Token Plan独立；选择模型与配置接入分离；自动发现按端点能力而非SDK/Custom划分；思考按真实支持提供档位，未知状态不丢弃。目标仍是同一配置、可切换的多接入使用，不是转向另一套系统。下一项需用户选择，本轮只核对计划、不实施延期项。

### 0004-D：同一 Call 的工具自动重试

当前四个只读工具尚无已确认、可复现且值得自动重试的临时故障场景。已有失败 Output 返回模型、由模型决定新 Call 的路径可用；`RepositoryError::Io(ErrorKind)` 在工具层被简化为 `Io`，只说明未来重试可能需要保留分类，不能作为现在实现重试的需求依据。此前提出的整个 Call 重试或局部续做均未被采纳为实现决定。

对照证据：本地 Codex `f3c3fe7` 的 `tools/registry.rs::handle_any_tool` 单次分发，`tools/parallel.rs::failure_response` 将普通非致命错误配回原 Call；`tools/orchestrator.rs` 的沙箱拒绝后重试属于专用权限机制。此次核对未发现通用工具自动重试或遍历断点恢复；结论不覆盖外部工具内部实现。

启动条件：出现可复现的临时工具故障，能够明确分类、确认上次执行已结束且可安全重复，并证明在同一 Call 内自动重试比交回模型处理更合适。届时再确定重试单位、次数、总期限、取消、尝试记录和唯一最终 Output，不将所有 I/O、执行结果不明或容量不足统一归为可重试。

### 架构治理证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 部分 I/O 推进失败验证 | 当前测试替身在 append 写入前失败；恢复测试已覆盖无换行尾部和完整坏记录，但未直接模拟 write/flush/sync 中途失败 | 更换 writer、同步策略或存储介质，真实运行出现写入损坏，或准备把 durability 作为独立质量门禁 |

### 后续功能触发

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 组合根收敛 | 正常与托管 TUI 两条装配路径目前尚未出现已知行为漂移 | 出现第二处必须跨入口保持一致的共享策略参数，或两条路径实际产生差异 |

### 0003 证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 真实 Provider 自动压缩端到端探针 | 确定性测试已覆盖完整控制流，真实 compactor 与 `--debug-compact` 已分别验收；尚缺一次可重复的真实闭环探针 | 更换模型或 profile、真实交互对闭环产生疑问，或学习者明确要求强化线上证据 |
| 系统化摘要质量评测 | 单一虚构样本已覆盖目标、决策、证据、待办、不确定性和失败信息；不足以证明复杂历史的长期保真 | 修改压缩 prompt、模型或 replacement 结构，或真实恢复暴露事实遗漏 |

### 0003 性能与诊断

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 超大历史 TUI 性能与虚拟化 | 500 Turn、5 Session、5 checkpoint 已验证正确性；没有证据表明当前需要分页或虚拟化 | 实际大 Thread 出现可感知卡顿，或学习者明确选择性能基准专题 |
| 恢复修复详情展示 | 时间线已区分 `Interrupted`、`CallOutcomeUnknown`、失败 Turn 和未交付消息；目前没有诊断不足证据 | 真实损坏 Thread 无法凭现有状态定位恢复动作 |

### 0003 交互与适配器增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 主动请求模型提前压缩 | 自动压缩和持久 checkpoint 已满足当前需求；候选指 TUI/Agent 中主动请求模型生成摘要的入口，已有 `thread compact --summary-file` 由操作者提供摘要。新入口仍需定义反馈、失败语义及与活动 Turn 的互斥边界 | 学习者确认存在主动提前压缩的真实工作流 |
| 精确 DeepSeek tokenizer | 当前 adapter 估算有意偏保守，真实 Provider usage 是 hybrid 计量锚点；不接受无法证明同构的“伪精确”实现 | 获得与服务端模型版本和 chat template 可验证匹配的官方资产，或保守估算造成不可接受的提前压缩 |

## Closed

| 阶段 | 关闭结论与证据 |
| --- | --- |
| 模型SDK/自定义共存及首项调整 | 2026-10-09用户确认验收通过；四类接入、MiMo认证边界、同Thread回切与接入首项完成。技术/真实样本见[模型服务能力](../capabilities/model-services.md)与[人工测试流程](../guides/model-service-testing.md)；后续为同体系接入优化 |
| 0005 | 实现与逻辑测试完成，整组用户验收通过；配置实现提交 `30ccc0a`，验收关闭提交 `bf1eaee`。证据见 [0005 收束记录](2026-09-29-practice-0005-closure.md) |
| 0004 | 无界面验收完成；合并的 TUI 验收随 0005 通过，D 仍有条件延期。历史证据见 [0004 收束记录](2026-09-28-practice-0004-closure.md)，联合验收结论见 0005 收束记录 |
| 0003 与架构治理 | 已完成学习复核和既定整改；历史范围、限制及证据入口见 [阶段关闭事实快照](2026-09-28-closed-stage-facts.md) |

实验来源和后续顺序见 [PRACTICE_PLAN](../PRACTICE_PLAN.md)。新主题须由学习者明确选择后进入 Active，不把 Deferred 当作自动执行队列。


## 真实服务样本原文

## 2026-10-09 Chat思考技术样本

MiMo Token Plan共3次短生成请求、9.07秒：SDK开启思考的工具往返，以及同方言自定义Chat恢复后续问通过；工具助手的思考状态已持久保存。测试使用隔离会话，用户配置字节保持不变，未修改原凭据或会话。没有MiMo API请求，也没有追加严格391质量样本。DeepSeek测试未取得可用凭据，因此没有发出/models查询；能力来源保留官方声明，不宣称真实元数据获取或DeepSeek生成验收。这些样本不替代终端交互与满窗口质量验收。

## 已取得的真实服务证据

2026-10-07，使用本机服务、未发送Authorization：

- health：status ok、max_context262144、指定Qwen模型、api_key false。
- Chat普通请求：reasoning_effort none，max_tokens64，返回391、finish_reason stop、usage，约1.52秒。
- Chat SSE工具调用：返回read_file、JSON参数path=src/main.rs、调用ID、finish_reason tool_calls、usage及[DONE]，约6.22秒。
- Responses直接普通请求返回391/status completed/usage，约0.3秒；SSE工具探测返回function_call及response.completed完整output，约3.45秒。
- 阶段1修复后应用端trace：真实仓库工具闭环完成，包含模型请求、工具入队/执行/结果提交及turn_completed，终态completed。ask样本正确给出main→app::run→config::load，引用src/main.rs:7和src/app.rs:3。
- 启动级profile来回切换：本地Strata→DeepSeek→本地Strata，三个ask请求均返回391；DeepSeek仅使用本地已有环境配置，临时运行目录中的凭据副本在验证后立即删除，未提交或回显密钥。此证据验证profile路由，不代替TUI菜单交互验证。
- 阶段2确定性会话回切：同一Thread创建3个Session，12条旧用户/工具/回答事实保留，共享执行runtime完成计数1→2→3；UI测试验证草稿、历史锚点、当前选择no-op/不可用/运行拒绝及fresh计量。118项bin回归、模型专项与宽窄短窗独立复核通过。实际TUI手感仍由用户人工验收。

2026-10-08补充：Responses应用ask返回391；仓库trace通过5次模型请求完成工具闭环，终态completed。同一隔离持久Thread执行Chat→Responses→Chat，后两次回答正确保留`cedar-391`标记、main→app::run→config::load及文件证据，包含旧工具调用/结果历史。全套测试通过（lib39、bin119通过/1忽略及集成测试），Clippy、fmt、编译及独立只读协议复核通过。

直接API探测和应用端验证分别记录；以上等待时间只表示本次样本，未进行256K满窗口质量测试。实际TUI手感由用户人工验收。隔离构建时，将上述manualExe改为`target/model-preview/debug/codebase-agent.exe`。

2026-10-09，使用本机已有MiMo Token Plan凭据进行约7个有界请求，SDK实际经genai MiMo适配器，用户配置字节保持不变：

- 默认API端点首次返回认证失败；核对后明确使用Token Plan原端点，不在产品中自动回退或混用两类凭据。
- Token Plan SDK普通问答已认证并接收完整响应，但未满足严格“全文等于391”的样本条件；保留该失败，不放宽通过规则。
- Token Plan SDK工具往返通过；同一隔离fixture Thread执行SDK→原自定义→SDK，三个新Session通过，回切联调约14.90秒。
- 没有适用的MiMo API凭据，API接入仅采用确定性本机wire验证，不宣称真实API验收。DeepSeek SDK真实云端测试未在此样本范围内。

本轮样本验证SDK传输、工具往返与回切，不证明所有问答样本、满窗口或思考模式质量。真实联调是显式忽略测试，普通测试不会调用云端。

同日用户确认本轮验证通过，包含接入方式首项与初始焦点调整；本轮交互验收关闭。后续接入优化范围见[模型管理方案第12节](model-access/model-service-management.md)，思考开启和满窗口质量未因此标记完成。
