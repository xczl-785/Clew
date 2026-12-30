# S22-D Skills同步：参考核对与行为草案

本记录保留S22-D形成方案时的问题简述、固定源码证据、比较和建议，不作为现行实现状态。用户已接受方案并授权按[渐进计划](../../archive/skills/skills-sync-plan.md)实施，现行行为归[Skills规则](../../../capabilities/skills-local-packages.md#行为规则)。当前阶段归[STATUS](../../STATUS.md)；原完整范围归[Skills S22-D](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/SKILLS_DEFERRED.md#s22-dskills环境同步全盘核对与改造)。用户2026-11-05明确启动本专题调查与方案；World State已技术交付，其用户体验验收仍单独保留。

## 问题与完成条件

目标是在保持正文按需读取、真实权限及稳定前缀的前提下，使Skills目录及时反映来源变化，刷新可强制执行，扫描结果不会被迟到任务覆盖，并通过已有World State形成可恢复的宿主更新。要完整覆盖发现/监控/目录发布/正文与授权/持久恢复/压缩子方/容量，不以新增一个watcher或搬动一条消息提前关闭S22-D。

不重新建设通用World State，不扩大到S18角色体系、S24其他元数据、S25脚本安装审批或S27远端来源；S23动态工具声明仍独立。项目规则迁入另有Deferred，本专题只检查是否影响共有请求和缓存，不顺带实施规则热刷新。

研究结束须能决定：复用哪些成熟组件；刷新生效边界；不完整结果与删除的区别；目录与正文各自的更新规则；接入已有World State的方式；迁移旧路径的保护条件与验证场景。行为草案集中纠偏后再落实代码切片，不因“开始”跳过已约定的控制面对齐。

## CBA实施前基线

基线为`b3f0ca5`，开始时工作区干净。CodeGraph对本题未返回有效目标，随后以实际源码核对。未运行代码测试或修改生产代码。

| 入口 | 已有能力与缺口 |
| --- | --- |
| `src/skills/roots.rs::discover_roots` | 推导用户、应用、项目祖先与额外来源；保留尚不存在的候选路径，不创建安装目录 |
| `src/skills/catalog.rs::discover/scan` | 有界扫描、规范路径身份、同名歧义、complete与诊断；默认深度8、每根10000条、候选512、目录文本64KiB；I/O与上限可使不完整，坏包隔离与根缺失不完全等价 |
| `src/skills/session.rs` | 当前目录、禁用配置、Turn授权；有refresh_requested和授权generation，但discover不捕获可校验的发现revision，install_catalog直接覆盖 |
| `src/agent/skills.rs::refresh_skills` | 每Turn重新扫描，部分输入/压缩也刷新；使用共享执行域；Exclusive占用时保留原目录并延后。尚无文件监控、合并扫描及拒绝迟到结果的完整协议 |
| `src/tui/skills_interaction.rs` | 已支持`/skills refresh`、管理界面r和启停；当前刷新入口会await扫描，共享刷新标志可能被不同消费者取走，需要核对交接和界面响应 |
| `project_skill_catalog` | 每请求在前缀重新投影目录，并重新投影usage manifest可用性；目录变化及旧清单投影变化均可能改写共同前缀；尚未接入World State |
| 正文、使用事实及父子链路 | 已有显式选择、实际重读、组提交、Turn授权、usage manifest、checkpoint与all/none；不能借目录迁移删掉这些能力 |

这说明需要调整的不只是目录发送位置：发现结果的接纳、历史使用线索的稳定性和监控资源生命周期必须一起核对。

## 固定参考

### Codex

本地`D:\Program\codex`，HEAD `013972416711fafcc05fee618d42d22d1a4e3c7c`，调查前后干净。只读实现与测试，未执行参考仓测试。

- 来源和缓存：`codex-rs/ext/skills/src/host_roots.rs:27`、`host_service.rs:177/303/446`。配置相关key，32项缓存，Arc/OnceCell合并同key装载；clear/force换cell，旧调用仍可完成。加载有并发与扫描上限，保留来源顺序。
- 生效边界：`core/src/session/turn_context.rs:1107/1310`。宿主快照在Turn创建时捕获，Step贡献方使用该Turn快照；并非文件变化立即替换当前Turn。
- 监控：`app-server/src/skills_watcher.rs:25/138`、`file-watcher/src/lib.rs:308/678/794/818/889`。复用notify 8.2.0；实际Skills链路10秒throttle，合并事件后清cache和发SkillsChanged。缺失目标监听最近现有祖先并向目标迁移，registration引用计数与RAII释放。
- 监控限制：notify错误主要记录warning，初始化可noop；该链路未发现need_rescan或周期补扫。系统/插件和远端来源各有独立生命周期，不能声称所有root都被统一观察。
- 扫描完整性：`loader/discovery.rs:55`、`loader/host_merge.rs:198`。宿主skills与错误一起缓存，没有统一“部分失败拒绝替换last-good”的合同；cloud的授权generation和保旧更严格，不能拿cloud保证替代host实际行为。
- 目录与预算：`render.rs:32/126/331`、`world_state_catalogs.rs:175`、`world_state.rs:48/167/242`。目录真实接入World State；优先保身份再分配描述，有省略/hidden/empty/unavailable的领域说明；压缩丢正文后重发完整目录。复杂混合预算针对多环境，不直接搬入CBA。
- 正文：`provider/host.rs:49`、`host_outcome.rs:116`。目录快照不变不等于正文冻结；host按需读文件。目录文本不授予读取权限。executor续页可固定旧快照，是另一语义，不能推广为host实时重读。

可借鉴：notify、缺失路径观察、一次扫描合并、稳定目录视图、清空与预算省略区分，以及World State接入。不能照搬：Turn冻结时点、宿主部分错误缓存、较弱持久失败处理和多来源插件平台。抽取Codex代码须检查Apache-2.0等适用许可；优先直接复用底层库和行为，不增加兄弟仓路径依赖。

### DeepSeek Harness

本地`D:\Program\deepseek-harness`，HEAD `619162c7f8a7f028e2e23f559ceef11822770f2d`，干净，为`xczl-785/deepseek-harness` fork。只读未跑测试。

- `packages/skill/skill-filesystem/src/index.ts:129/393/487/650`：Chokidar 5.0.0、atomic/awaitWriteFinish、缺失路径fs.watchFile；事件microtask合并，第一方写入也invalidate，关闭注册后旧回调失效。资源文件不自动都进观察范围。
- `packages/skill/skill/src/index.ts:391/482/520/622`：注册作用域revision使completed cache失效；扫描中revision变化最多再扫一次，再变则incomplete，不缓存。complete结果最多128项；无inflight扫描合并、TTL或公开force刷新接口。
- `packages/skill/tool-skill/src/index.ts:213/328/348`：Step前取完整目录；不完整保留last-good；首次空不发，变空发tombstone，恢复按typed source及保留surface判定是否重发。目录使用专用typed user/message，明确没有并入runtime WorldState。
- 目录摘要只比较name及裁剪后的description，不包含provider/path/正文等；同名同描述换来源不通知模型。同名按来源层级覆盖，与CBA并列歧义不等价。
- `skill-filesystem/src/index.ts:206/719/793/856`：正文每次读取，未冻结正文revision；坏YAML或非法字段可能被跳过但扫描仍complete，因而“任何异常都不删除”并非实际保证。目录无总字节/条数预算，不能替代CBA已有容量门禁。
- watcher启动失败与部分I/O会影响complete；get仅检查取消及所读name，缺少CBA式专门usage manifest和强一致的正文代次协议。目录继承仍不等于执行授权。

可借鉴：观察只使缓存失效、来源revision、防旧注册回调、完整性和last-good、Step边界发布。不采用其用户消息载体、同名覆盖或去掉本地容量约束；不引入Node/Cordis运行时。

### OpenCode

已实际读取官方仓库与发布信息。稳定[v1.19.5](https://github.com/anomalyco/opencode/releases/tag/v1.19.5)固定`810c0eba1a7348036f8bdf61e6632d0c36c6876c`；V2 dev固定`9b860751956244afd7acf53fc3529a2f209c0712`。已有临时checkout停在`1e4ad075`，调查另获取dev新提交，核对关键文件无变化并读取新fork代码；不把checkout HEAD误报为dev固定版本。只读，未运行测试或安装依赖。

- V1已发布路径：[skill/index.ts](https://github.com/anomalyco/opencode/blob/810c0eba1a7348036f8bdf61e6632d0c36c6876c/packages/opencode/src/skill/index.ts#L173)、[session/system.ts](https://github.com/anomalyco/opencode/blob/810c0eba1a7348036f8bdf61e6632d0c36c6876c/packages/opencode/src/session/system.ts#L107)。InstanceState缓存发现及正文，每Step将目录放入system；没有Skills已发送基线或专用自动刷新。工具取缓存正文，不能作为CBA按调用重读最新版的替代。官网Skills文档面向V1，且目录位置描述与该tag源码也有差异。
- V2来源：[config/plugin/skill.ts](https://github.com/anomalyco/opencode/blob/9b860751956244afd7acf53fc3529a2f209c0712/packages/core/src/config/plugin/skill.ts#L35)。100ms debounce、单槽事件队列及串行重扫；支持缺失目录祖先、链接入口和目标观察。实际使用`@parcel/watcher 2.5.1`及Node fs.watch，scope退出回收订阅；不为Rust引入其Node原生包装。
- V2目录：[skill/instructions.ts](https://github.com/anomalyco/opencode/blob/9b860751956244afd7acf53fc3529a2f209c0712/packages/core/src/skill/instructions.ts#L35)、[instruction-state.ts](https://github.com/anomalyco/opencode/blob/9b860751956244afd7acf53fc3529a2f209c0712/packages/core/src/session/instruction-state.ts#L21)。目录过滤、排序与来源采集分开；首次system基线，后续InstructionsUpdated持久变更正文和内容blob；压缩推进epoch并建立新基线。该机制可借鉴，但属于dev，不能当稳定版成熟交付承诺。
- 限制：[skill-scan.ts](https://github.com/anomalyco/opencode/blob/9b860751956244afd7acf53fc3529a2f209c0712/packages/core/src/config/plugin/skill-scan.ts#L7)把一些目录/文件读取失败处理为空/跳过；通用Instructions支持unavailable，不等于Skills来源正确区分不可观测与删除。正文仍取当前缓存；目录同名覆盖和CBA规范路径并列不等价。
- 重试：[runner/llm.ts](https://github.com/anomalyco/opencode/blob/9b860751956244afd7acf53fc3529a2f209c0712/packages/core/src/session/runner/llm.ts#L223)在重试也重新准备context，不沿用CBA固定PreparedModelRequest合同。fork可继承父方最新指令而非fork边界当时状态；不能直接替换CBA all/none与权限背景规则。

可借鉴失效后重扫、缺失路径/链接观察及来源/目录/工具分工；保留CBA的真实读取、有界发现、完整性、身份与重试规则。未找到可直接对应CBA手动force入口的证据，不把内部reload函数当用户功能。仓库MIT；本轮不复制实现，不引入Effect/SQLite/插件平台。

### 可复用监控基础

已实际读取[notify官方文档](https://docs.rs/notify/8.2.1/notify/)与[Event::need_rescan](https://docs.rs/notify/8.2.1/notify/struct.Event.html#method.need_rescan)，当前文档版本8.2.1。编辑器可用替换方式保存，目录删除需要观察父层；大目录和某些文件系统可能漏事件。库提供原生后端与PollWatcher，不负责CBA扫描接纳与模型发布语义。

[notify-debouncer-mini](https://docs.rs/notify-debouncer-mini/latest/notify_debouncer_mini/)适合合并重复事件，[full](https://docs.rs/notify-debouncer-full/latest/notify_debouncer_full/)提供更完整rename关联。CBA需要的是失效后重扫，不需要自己复原逐文件操作历史；首选notify原生事件加现有调度中的合并标志，是否采用额外debouncer在架构切片时按实际所需核定，不先引入完整重命名状态机。调查时以上为组件候选；实施后已采纳notify 8.2.1（见[来源与许可](../../../licenses/notify/SOURCE.json)），未引入额外debouncer库。

## 推荐行为草案

1. **来源变化与模型发布分开。** watcher只标记“目录可能变了”，不直接改目录、History或权限，不主动发起新Turn。重命名/删除仍以重新扫描确认为准，不在事件回调里维护第二份目录。
2. **完整快照与发现代次。** 启停、手动刷新和监控失效推进发现revision；扫描捕获来源及策略代次，迟到结果不能覆盖后继状态。它与Turn显式授权代次分开。对同一SkillsSession合并并发扫描，变化期间只保留一次后续刷新意图，不创建无限重试循环。
3. **安全时点接纳。** 自动刷新在下一可用Step边界生效；不改变正在发送的请求和其重试。共享执行域Exclusive占用时只记待刷新，回收后执行。UI空闲时可更新候选，但不等待扫描而冻结输入；初次目录尚未就绪不伪装空目录。现有`/skills refresh`和管理界面r在命令提示/帮助中可发现；强制刷新绕过已有目录缓存，实际完成后才提示完成，忙时明确排队。
4. **观察可降级，删除不能猜。** 缺失root观察最近存在祖先，创建后重新布局；错误/rescan信号要求完整重扫。每新Turn请求完整核对作为静默丢事件补偿，仍服从Exclusive例外：协调续接可暂用旧目录，回收后补扫；普通Step只按失效刷新，重试不扫描。手动force始终可用；不承诺所有文件系统实时无遗漏。监控不可用与目录扫描不完整分开，前者不使已成功扫描的目录失效。扫描不完整保留上次完整目录并标为未核实，仍按当前已知启停规则过滤，不宣称其中各包当前仍可读。首次没有完整视图则明确未就绪/不可核实，普通任务可继续，当前显式要求的Skill仍沿既有失败停止规则；不能伪装完整空目录。首轮采用整个来源集合完整后才替换last-good的直接策略；A根扫描成功/B根失败时，不凭本轮缺项删除A根旧包，也不另建按根版本合并。当前配置的明确禁用仍即时过滤；完整扫描确认删除/坏包后发布替代视图，实际读取失败仍如实返回。恢复后再发布当前视图。
5. **目录接入现有World State。** 增加Skills目录分区，身份用规范化路径及来源，内容包含名称、描述与现有调用策略；同名不同资源继续并列，名称解析保持歧义拒绝。首次完整、不变不发、变化追加分区替代；空目录明确为空，来源不可用、预算省略和删除分开表达。不另建目录已发送基线，不依赖模型自然语言或工具缓存恢复它。
6. **稳定历史线索。** 移除旧目录前缀投影；当前可用性由新目录分区表达。已持久usage manifest在普通请求中保持原样，不再每Step回头改其可用性；显式要求有效性独立检查，压缩时仍复验并形成新的checkpoint。manifest状态文案明确为当时的历史观察，当前可用性以新Skills分区为准，不能保留正文却让模型误认旧Available为当前授权。否则只搬目录仍会留下另一处缓存前缀变化。
7. **正文按需取最新。** 保留显式失败停止、自主失败Output、Turn授权和同名身份不替换等合同。正文编辑而目录元信息/策略不变，不强制重发目录或重注入全部正文；之后读取取得最新文件，旧正文仍是历史事实，历史使用不授新权限。资源读取也沿原校验，不建立版本仓库或自动执行脚本。
8. **目录容量有界。** 先稳定排序，优先保身份与最小描述，必要时省略并标出不完整展示；展示预算不冒充扫描失败，也不把未展示包判为删除。候选、实际协议、显式加载检查与压缩replacement使用同一已接纳目录视图，完整请求超限仍走原门禁。
9. **恢复与子方。** 目录借已有World State事件/checkpoint持久化，失败不前进基线。压缩后的第一份请求带当前目录；重开先核对当前来源再比较。子方all/none均独立发现并按自身策略生成目录，继承正文/使用线索不恢复读取权限；目录通知不变成用户发言。

以上为推荐方案，源自现有合同与参考适用判断，不宣称三个外部工程共同提供全部保证。具体监控合并窗口、UI任务所有者及预算分配在行为集中对齐后再按最小实际结构落实。

## 渐进安排与验证边界

| 阶段 | 交付结果 | 必须验证 |
| --- | --- | --- |
| 1 基线与来源接纳 | 核对已承担能力，分开发现revision/授权generation，拒绝迟到结果，统一手动force和并发刷新；保留原目录投影 | 启停/刷新与扫描竞争、取消、Exclusive、首次目录、显式选择及UI响应 |
| 2 目录迁入机制 | 增加Skills分区，删除旧前缀目录与普通请求的动态清单改写；稳定预算与完整性说明 | 真正Chat/Responses请求的首次/noop/变化/空/未核实/省略；容量、持久失败、固定重试 |
| 3 成熟监控接线 | notify及缺失路径观察、事件合并、回收、错误补扫，安全边界刷新与每Turn补偿 | 真实文件新增/编辑/重命名/删除、root不存在/重建、漏事件/错误、关闭迟到回调、长命令回收 |
| 4 全链路收尾 | 压缩/恢复/子方、文档/Deferred、日常替换和用户体验 | 全S22-D七项共同验证；离线前缀与真实模型缓存指标分开，不凭mock承诺命中率 |

每两个阶段轻量复核，范围内连续推进；事实真实性、权限、输入丢失或恢复问题即时处理。首轮方案不包含字段级目录差量、动态ToolSpec、远端来源和持续轮询所有包正文；这些不因本专题启动而自动实施。

## 草案聚焦复核

已做一次独立只读核对：未发现目标/现行合同的阻塞冲突；补清Exclusive例外、两根部分失败的整体保留策略及历史manifest状态措辞。该复核只针对行为草案，不代替实现测试或用户集中纠偏。
