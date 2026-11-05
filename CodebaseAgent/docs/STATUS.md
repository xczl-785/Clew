# Current Status

本文只拥有当前阶段、活动切片、推荐动作和门禁；延期主题及重新启动条件见[Deferred](DEFERRED.md)。稳定规则见[行为契约](contracts/BEHAVIOR_CONTRACT.md)，当前能力见[能力索引](capabilities/README.md)，已结束阶段的证据见[Archive](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `Persistent conversation usage installed; user restart verification pending` |
| Active | 用户确认的Thread JSONL计量、统计恢复和三语TUI已完成验证及编译替换；旧对话从已记录请求续算，历史缺计量明确提示 |
| Recommended action | 用户重启CBA，打开同一对话检查/usage，新增请求后再次重启验证累计及最近模型；旧Sol仍须F6明确采用并重新应用自动预算 |
| Open decision | 按当前授权统一交付，不做旧二进制兼容或回滚适配；此前Deferred主题不随本轮重开 |

## Active

### 对话用量持久化与重启恢复（2026-11-05）

用户确认用量直接保存在原Thread JSONL，授权完整实现、验证和统一交付，不做旧版二进制兼容或回滚适配。参考deepseek-harness619162c的持久事件/纯统计投影机制，保留CBA只统计已接受普通样本及缓存字段缺失语义，不复制通用插件投影框架。

新增ModelUsageRecorded及新Thread头usage_tracking声明，旧头缺失标为历史不完整，不迁移或补造旧计数。用量持久提交先于实时观察，恢复从完整Thread记录累计/最近实际模型，复用UsageSnapshot；主线程与子Agent隔离、压缩不清零、不进入History，不改变prompt_cache_key和前缀。样本计量已提交而随后助手提交失败仍保留计量；计量提交失败不发布实时观察，停止Session，重开按实际完整记录恢复。

新头及采样持久用例先红后绿，核心usage筛选23项通过；完整库332项、应用622项（17项既有忽略）、恢复/崩溃/显式自动压缩/原生Responses/子Agent恢复58项通过；三语本地化7项、格式、差异及修改文档本地链接检查通过。独立跨层复核未发现实质问题，指出的命令帮助仍称本次会话已同步修正三语。

额外CLI检查为9通过/4失败：诊断日志在沙箱不可写产生stderr，启动workspace保护用例仍期待旧错误文案。用修改前已安装程序与本轮程序对比相同隔离fixture，二者均出现同样日志警告及新保护文案；本轮未扩展修复这些CLI断言。不调用真实模型，不修改用户旧计数。

日常脚本已完成debug应用及MXC helper编译替换，不改PATH；安装程序与构建产物SHA-256一致（3eab2804f062a01d07ee092711ab3527bb6b4e4d22bdc562e8e108479590ef0b）。实际服务与再次重启显示由用户后续测试，不宣称已补回旧记录缺失的用量。

### 模型选择器布局与缓存统计恢复研究（2026-11-05）

用户确认分层方案并授权直接编译替换。选择器底部增加分隔、模型优先标题，预算/阈值模式与来源分别展示；宽窗口两列、窄窗口单列，统一十进制K/M，操作按完整快捷键分组换行。操作/目录/记忆错误优先保留，短窗口保留列表。所有产品文案使用简繁英本地化资源；中文代码字面量仅为测试fixture/assert。删除底部混排官网日期，不通过解析译文剥离字段。使用实际TestBackend验证三语、宽窄及短窗口，未调用真实模型。

首轮整组应用测试618项通过、17项既有忽略，本地化资源7项通过。独立局部审查指出短窗口丢管理快捷键及解析翻译标点两处问题，均已修正并补短窗口回归；修正后选择器30项及本地化7项通过，复核无新增问题，格式与差异检查通过。日常脚本已完成debug应用及MXC helper编译替换，不改PATH；用户重启后检查实际显示。

缓存统计只读研究确认当前明确为进程内数据：ModelUsageMeasured由采样成功点发入Trace，TUI按主Session累计；ThreadEvent无usage，RestoredSessionView无统计，TUI重建无条件default。ThreadId与缓存key可以延续，并不恢复计数。推荐将每次已接受普通采样的用量及实际模型身份作为Thread计量元数据持久化，恢复时单次投影累计/最近样本，再追加实时计量；不进入模型History、不改变前缀，主线程与子Agent保持隔离，压缩不清累计。需保留缺失/零/异常区别及旧历史不完整标记。旧Thread及现有安全日志缺乏完整计数，不能可靠补历史。独立事件会增加一次落盘同步并影响旧二进制格式兼容；若附加既有提交需先明确采样接受与历史提交失败的统计口径。本轮只研究，未实施计量持久化。

### 自动上下文预算与容量资料同步（2026-11-05）

用户确认容量获取/设置闭环并授权快速实现、正常推送。本轮不安装。根因是Sol未列入容量文档回退，API目录无容量字段，首次采用262144兜底后保存为普通profile；原同步只创建缺失项，不更新已有值。SIWC独立目录已有500000，与API配置无跨服务误去重。

已补Sol官方API窗口1050000/输出上限128000（核对官方模型页），保留请求输出8192。profile窗口及阈值分别auto/manual，缺省manual保护旧配置，新SDK/SIWC默认auto；F6明确采用自动预算，F5刷新；来源、作用域及依赖salt保存，重启后再次采用稳定。有效接口资料优先，同作用域字段缺失保留最后有效接口值，换作用域重新判断；manual字段及当前运行快照不覆盖。auto阈值随窗口重算，冲突不提交整批配置。

新增Sol回退、scope隔离、manual/auto与冲突原子性、管理采用/刷新/重启/冻结快照、F6路由回归。Sol缺失回退先红后绿；随后重启作用域稳定性用例发现F6首次接纳未保存salt，已在原模型记忆持久入口补齐。最终应用整组617项通过、17项既有忽略；7项本地化资源校验、格式、差异及本地文档链接检查通过。已验证最终作用域恢复修复后整组结果。不调用真实模型，不编辑用户现有预算，不安装；已核对安装程序SHA-256仍为60bea633e22ef261fdf19da6e584b3a6e8f0dc2f316fb0e5fc784e8e217df0b0。旧Sol需要用户以后在新构建中F6采用，而非靠猜测默认值迁移。

后续安装（2026-11-05）：用户明确要求直接替换。已用日常脚本编译0f7cb90并安装debug应用及MXC helper，不改PATH；安装程序与构建产物SHA-256一致（7127c8097e96eb4696aed940f83cf838d686f3d852789e88204d8b37a615515a）。没有编辑用户现有profile；已说明旧Sol先F6采用自动预算，随后按原流程应用，目录刷新与当前运行快照生效是两个阶段。

### 缓存命中排查与最小Skill前缀修复（2026-11-04）

用户截图主线程50个已接受请求约4.5%缓存读取；API控制台读取121484、30分钟写入1549365、总输入1672162，服务端读取率7.3%，不仅是TUI显示问题。最新日志有51次请求、50个已接受原生状态，同一线程/原生scope，约1077.5秒，无压缩、重复原生item或call身份。prompt_cache_key沿根ThreadId稳定；模型请求每Step临时在尾部追加Skill目录，使已发送前缀不能持续保留。

追溯源头为2026-10-26 17:16:20 +0800提交e2de8d9；后续未改该尾部逻辑。当时参考Codex235e145已具备目录基线比较、无变化不重发、变化追加并持久化，任务书也提示请求重建不等于内容变化。CBA将完整world state/缓存优化延期时未保留这层前缀连续性；不是2026-11-04新增缓存key造成。用户明确要求先完成缓存流程，Skill只做最小内容，其余记Deferred。后续进一步要求将Skill监控、目录发送、增量world state的全盘核对和必要改动统一记录为SKILLS_DEFERRED的S22-D完整专题，未来在该项完整完成，不拆成互相遗漏的独立优化。

本轮仅把Skill环境目录改为固定前缀；CompactionSummary仍为首项，目录紧随其后。普通采样、显式加载容量检查和压缩容量检查共用project_skill_catalog；不改持久格式、缓存key、工具集或SDK参数。真实目录变化允许重新冷写；完整world state、已发送基线、目录持久快照/变化追加、细粒度增量继续由SKILLS_DEFERRED维护。

离线重建50份已接受状态的输入序列，在假设目录恒定时，49对持久历史都为追加；旧尾部布局的完整输入前缀匹配0/49，固定前缀布局49/49。这只验证项序列，不模拟服务端tokenization/缓存。已补工具循环、跨Turn、重启、真实目录变化及压缩摘要顺序回归用例。最初按用户不编译不安装要求完成静态检查；用户随后要求先编译安装再更新文档。Skills运行时11项及压缩3项、模型102项、应用612项通过，17项既有忽略；包含此前Custom Responses配置/选择/多轮用例。日常脚本完成debug应用及MXC helper构建安装，不改PATH；安装程序与构建产物SHA-256一致（60bea633e22ef261fdf19da6e584b3a6e8f0dc2f316fb0e5fc784e8e217df0b0）。已通知用户重启测试；用户随后反馈31请求、输入1366583、累计命中94.7%、最近87.2%，当前测试链路取得明显改善；不推断其他接入或目录变化场景全部验收。Skills完整环境同步仍延期。

### Custom Responses原生思考与档位（2026-11-04）

首次交付时用户接受外部调研建议并授权实现、推送，明确不编译，继续测试已安装1a5d1fe对应程序。用户反馈本次暂未再报错，缓存命中率低，等待数据量增大后再观察；本轮不调整缓存、不持久化usage。

应用按协议校验Custom Responses思考策略，不再套用Chat方言/声明限制；底层复用既有ConfiguredModel Native请求、原生History与密文权威规则。档位优先接口实际资料，其次模型profile可选responses_reasoning_levels声明；未知时提供带三语说明的手动标准档位及关闭，不把它们当作已确认能力。新表单默认ServiceDefault，旧profile不迁移。显式切换到Chat时清除Responses专有档位并重置Off。没有新增任意字段模板、重试或协议回退。

已补配置校验、能力来源优先级、未知/已知选择项、新建默认和API/Custom多轮/压缩/缓存亲和回归用例。首次交付仅执行格式、差异、静态复核及7项本地化资源/占位符校验，未编译安装。后续用户授权先安装缓存最小修复时，已执行上述配置/选择/多轮用例，随模型102项及应用612项回归通过；现已与缓存修复一同安装，实际Provider支持仍需用户测试。

### Native思考密文权威来源修复（2026-11-04）

运行30224的WARN明确为stream_event / response.completed / sequence816 / encrypted_content，status=completed且无服务错误。此前整项JSON相等将done与terminal之间的密文差异误判为协议失败，未保存或输出真实密文。

按用户要求使用external-exploration核对外部源码：[OpenAI SDK字段文档](https://github.com/openai/openai-node/blob/9854bd60f7e2a5840baa61d86d9a288d2127ae8f/src/resources/responses/responses.ts#L7656)明确指定流式回传output_item.done中的reasoning及密文；[Codex流解析](https://github.com/openai/codex/blob/71a4c070369fb761e51fd71009107f398d9f0f81/codex-rs/codex-api/src/sse/responses.rs#L386)从done接收原生项，正常completed读取身份/用量/结束信息；[OpenCode](https://github.com/anomalyco/opencode/blob/ffe6fed58334d921f64a86a8d86128bff5a4b566/packages/ai/src/protocols/open-responses.ts#L1325)将done密文写入reasoning元数据，completed只恢复特定工具/compaction而不覆盖reasoning。这些源码支持事件权威选择，不证明两份密文解密等价，也未找到其他客户端专门复现本次错误的证据。

本地只调整公共Native模式：done reasoning的encrypted_content作为接受/保存/续接原件，其他字段严格相等，密文非法类型仍拒绝；无done时保持终态来源，Off不变。没有采用忽略全部终态差异、删除思考、自动重试或新Provider框架。协议复现先红后绿；回归覆盖不同/缺失/null终态密文、身份/summary/content/phase冲突、非法类型，以及普通API多轮、压缩、实际工具执行与新会话恢复。最终协议27项加doc-test1项、模型102项通过；格式与差异检查通过。日常Windows脚本完成debug应用及MXC helper构建替换，不改PATH；安装程序与构建产物SHA-256一致（86fcc2df6a084d39ddae80f3c15f4f372acdb4a5a8c68c3bfe823b7ac3fbfe49）。未调用真实付费API，实际服务效果待用户重启复测。

### Native完成项一致性失败（2026-11-04）

新安装版运行39136已留下精确原因：stream_event / response.completed / sequence79，reason为completed output changed finalized native item；服务端status=completed、error和incomplete均缺失。本次约5.419秒后被本地Native done-vs-terminal整项JSON相等校验拒绝；不能据此断言是预算、服务端失败或具体字段错误。

已补充只含固定字段标识的差异原因（如encrypted_content、phase_presence、content.text、content.logprobs及other_fields），未知字段名和所有值不进入诊断，整项不一致仍拒绝，不改变准入规则。测试先红后绿覆盖密文、可选phase、正文、logprobs和未知键泄漏；协议crate26项加doc-test1项通过，模型回归102项通过。用户已授权直接替换后续诊断版本；已完成编译替换且安装产物SHA-256一致，需再次复现确定实际字段，再决定正确修复，不能将本片诊断增强称为根因修复。

### 正式诊断版本安装与复现准备（2026-11-04）

用户再现失败的运行39444仍为旧安装版223ae9f（SHA-256核对一致），只留下invalid_response/provider_response_parse，无法据此缩小具体拒绝分支。用户随后明确要求直接替换安装，覆盖之前暂不安装的约束。已用日常脚本编译5a44573并安装到默认cargo bin，包含正式诊断和TUI性能修复、不改PATH；正式安装程序与编译产物SHA-256一致（3f4c728d43823f363ba8e5505c0c1b69900b8276ce7ad898a4c7ca7c3a5ade1d）。未自动调用付费API。下一步由用户重启复现并正常退出，再按新日志确定根因。

### 正式Responses诊断与缓存重启核查（2026-11-04）

用户接受长期保留的正式诊断：SIWC临时模块迁为公共responses_diagnostics，API/Custom/SIWC共用。默认WARN输出失败阶段、固定原因、白名单事件/状态/未完成原因及服务错误code/type；DEBUG才记录实际请求计数/预算及失败结构/输出和思考token数，缺失数值不补0，无正常流逐token日志。请求投影、SSE解码、流事件、最终准入及EOF均接线，不改变现有响应接受或重试语义。白名单外值不透传，正文、思考、密文、ID及凭据不写诊断。本轮库321项与日志CLI集成5项通过，聚焦正式诊断/隐私复核通过；未发真实API请求、未安装。原协议失败的具体根因仍须新构建再次复现。

缓存核查结论：/usage累计和最近一次采样仅在TUI UsageSnapshot内存中，ThreadEvent及RestoredSessionView没有用量恢复字段；软件重启后即使恢复同一Thread仍从空统计开始。同进程切模型保留原TuiState统计，切换对话重新建立统计。恢复同一主Thread保留持久ThreadId、创建新SessionId，缓存亲和仍取原ThreadId，因此prompt_cache_key不随软件重启变化；服务端能否命中还取决于模型、请求前缀与服务端缓存存活。本轮只核查及说明，不实现持久化统计。

### 2026-11-04 OpenAI思考与模型列表体验修复

用户授权直接执行以下顺序，阶段一交付后立即供用户测试；阶段二不得替换已安装程序。

1. **思考与400**：普通OpenAI Responses接入已有原生状态保存/回放；按模型真实档位选择，修正新模型默认及未知能力静默关闭；保留安全、可操作的HTTP参数错误诊断。保持工具因果、恢复、压缩、缓存key和用量口径。
2. **阶段一交付**：先固定回归失败，再实现与聚焦回归，集中轻量审查；运行日常Windows构建安装入口，确认安装产物，提交并推送，通知用户开始测试。
3. **模型列表性能**：阶段一交付后独立测量打开、滚动、轮询与目录查询；只优化有证据的热点，回归验证并单独提交推送；不运行安装替换入口，不干扰用户测试的阶段一安装版。

阶段一技术完成：普通API Native思考、档位/未知能力及旧Off工作选择修正、安全400提示已实现；库319项、bin603项通过（17项既有忽略），另有三语6项、TUI反馈3项、重试12项、最小循环3项通过，格式及差异检查通过。已完成Windows debug应用与MXC helper构建安装（不修改PATH），已提交推送`223ae9f`，用户正在验收。真实模型效果由用户测试；自动验证采用离线HTTP替身，不读取或改写用户密钥、不自动发起付费请求。阶段二技术完成，明确不安装。用户追加整个TUI卡顿排查；已测得140模型纯列表绘制约1.2ms，管理view约306ms且同服务读凭据982次；按服务合并可用性/目录作用域并直接从已接受资料派生能力后约6–10ms、2次读取。账号周期刷新即使资料相同也触发全局view重建，是模型列表关闭后仍可能卡顿的路径；账号周期读取已改为无变化不刷新，显式加载仍保持；bin整组608通过、17既有忽略，最终账号6项复核通过。静态历史重绘2–3ms，大历史更新边界已记录到Deferred；临时性能探针已清理，保留确定性读次数及状态变化回归。已核对安装程序SHA-256仍为阶段一产物。用户追加SDK第二次回复协议错误，性能修复推送后继续排查。

### OpenAI SDK第二轮响应失败排查

用户测试安装版223ae9f，退出后已读取完整日志：同一新Thread首轮5次请求全部成功，第二轮Step1在约9.131秒后以`invalid_response/provider_response_parse`失败，已出现未确认过程预览，未接受工具批次。运行偏好为medium，profile输出预算8192；不能由此断言耗尽预算。

已确认诊断缺口：普通API的`responses::read_stream_with_scope`未接入SIWC已有的安全细粒度拒绝日志；公共Session将`response.failed`、`response.incomplete`、`error`同样归入Invalid，再映射为provider_response_parse。因此当前提示也可能包含服务端失败/输出未完成，不能证明是字段或协议不兼容。失败响应未持久化，现有证据无法恢复具体终态或拒绝字段；本次只分析，未据猜测改代码或替换安装版。下一次需记录固定阶段/拒绝码、白名单事件与终态原因、数值用量，不记录正文、思考或密文，再重试原场景。

### 缓存命中检测与 /usage

用户选择先做检测与显示，不做缓存优化、S23、持久化或成本计算。`TokenUsage` 增加 `cached_input_tokens: Option<u64>`；Responses、SIWC、原始 Chat 与 SDK Chat 读取缓存字段，SDK Chat 在 `prompt_tokens_details.cached_tokens` 缺失时回退 DeepSeek 顶层 `prompt_cache_hit_tokens`。`ModelUsageMeasured` 只在采样成功、响应规范化成功且提供用量后记录；失败与重试中的失败尝试不计。TUI 新增按需 `/usage`，显示本会话累计与最近一次请求；未报告不当作零，`cached > input` 显示数据异常，不持久化、不进入 History、不改变状态行。

验证：`cargo fmt --check` 通过；`cargo test --offline --lib usage` 12通过，`normalization_failure_emits_no_usage_observation` 1通过；子 Agent 另跑 `model::` 93、`agent::` 23、bin `usage` 4、context accounting 2、model retry 11，均0失败。未使用真实 Provider 验收 `/usage`。

当前局限：SDK Chat 的显式零仍受 genai `zero_as_none` 限制；会话累计只要有一次样本未报告缓存，缓存合计显示未报告；不持久化，恢复会话从无用量开始。下一步：用 SIWC 与 OpenAI SDK Responses 各跑多轮后运行 `/usage`，确认 Provider 返回字段、显示与命中率。

2026-11-04 续：OpenAI Responses 路径增加 `prompt_cache_key`，值为 root ThreadId；Custom Responses、OpenAI API SDK 与 SIWC 默认发送，SIWC 暂不带 session/thread 头，Chat 路径不发送。子 Agent 通过会话工厂继承顶层 root，嵌套子 Agent 同理；压缩继承 root，标题请求不发送。Custom 协议显示标签改为 `OpenAI Chat Completions` / `OpenAI Responses`，保存值仍为 `chat_completions` / `responses`。

验证：`cargo fmt --check` 通过；`cargo test --offline --lib` 316通过，`--bins` 595通过/17忽略；定向覆盖请求亲和、root/子 Agent 继承与三语标签。全量集成测试仍有 HEAD 基线存在的 `cli_views` 启动提示断言失败；`subagent_catalog` 并行干扰后单跑通过；未改启动代码。未使用真实 Provider 验收命中率。

2026-11-04 SIWC 长任务首测：78请求，会话命中1.4%，最近请求12.2%。该会话在14:44触发压缩（history 138→3，bytes 761066→30397），且混有子Agent请求，不能作为字段效果的干净样本；最近请求约5.5K缓存接近固定前缀，整段历史是否复用仍不明确。待新会话无压缩、无子Agent的多轮对照；若仍只命中固定前缀，再试`session-id`/`thread-id`头。

2026-11-04 统计口径对齐：`/usage` 改为 `cacheRead / (uncached + cacheRead + cacheWrite)`，解析 `cache_write_tokens`；压缩事件本身不计入会话，压缩摘要进入后续上下文；主会话标注“主线程”，子Agent独立；上次请求为诊断；失败/重试仍只计已接受样本。上述 SIWC 数字未含 cacheWrite，且当时未区分主/子；新口径仍排除压缩事件，可复测对照。

验证：`cargo fmt --check` 通过；`cargo test --offline --lib` 319通过，`--bins` 597通过/17忽略；覆盖 cacheWrite 缺失/零/畸形、压缩成功/失败、主/子隔离与三语显示。待 OpenAI API 多轮实测。

### 主目录启动诊断

用户截图显示从`~`直接运行触发`log_path_inside_repository`及`StateInsideRepository`。隔离HOME子进程已复现：默认工作区是cwd，Mac应用数据在HOME下，触发现有目录保护；没有更改沙箱权限、数据位置或默认工作区语义。修正为简繁英可操作提示，说明先进入项目或传`--repo`。构建器另排除本次外置卷自动生成的AppleDouble翻译附属文件，原件保留不清理。

验证：CLI三语/指定项目2项、国际化7项、日志13项通过；安装版在隔离HOME从主目录拒绝并给指引，指定本工程后实际进入TUI并Ctrl+C正常退出。具体证据见[启动诊断记录](archive/2026-11-03-home-startup-diagnostic.md)。用户实际模型任务验收仍独立。


### macOS Seatbelt提取与应用接入

用户2026-11-03授权按现有Windows提取方式实施。完整目标是Mac原生命令受权限约束，并复用现有长命令、取消、超时与有界输出；Windows MXC保持原后端。固定来源Codex `013972416711fafcc05fee618d42d22d1a4e3c7c`，本地参考只读，不成为编译或运行依赖。

- 本轮Todo（技术完成）：提取独立策略及必要进程逻辑、记录原文件/哈希/修改/许可证；临时夹具验证文件与网络限制；接入普通及恢复/子方会话；构建安装与回归。
- Constraint：无裸跑/扩权/失败自动重试；不把非零退出猜成沙箱拒绝；进程结果与命名范围内的回收确认分开；Mac原进程组之外的脱离后代和宿主hard-exit不作自动回收承诺。
- Deferred：PTY、交互输入、Linux、托管代理、跨应用后台服务、Mac保护凭据存储，沿现有专题启动条件或用户明确安排再进入。
- 验收：独立模块不依赖Codex目录；允许操作成功且越界失败、子进程继承限制、deny网络、双流输出/增量/取消/超时与同组回收原生夹具；应用工具真实接线与既有共享执行域回归。静态或模块测试不替代原生/应用/用户验收。
- 当前证据：模块27通过（含原生夹具）、CBA命令集成2通过、权限17通过，最后进程身份收尾后受限执行13通过。首次主工程宽回归显式排除13项已在HEAD基线复现的失败后1137通过/0失败/15忽略；发布前补应用入口和实际子Agent命令链路2项后，复跑1139通过/0失败/15忽略/13过滤；不称无过滤全库通过。独立审查提出的3项P1与1项P2已修正并复核；Mac原生debug构建安装完成。来源/许可证/安装与完整证据见[交付记录](archive/2026-11-03-macos-sandbox-extraction.md)。工作区未采用RouteLedger，继续由本文拥有当前状态，不引入另一套状态库。


### 项目规则对齐：独立投影与多来源发现

用户接受本轮范围与两阶段顺序，且要求先记录Deferred。对照基准为本地Codex源码0139724167，静态核对不等于已运行上游测试。

1. 阶段一：规则从基础system指令拆出，独立按user角色投影；不伪造用户提交或写入History事实，普通请求、Skills准备、压缩、恢复及跨协议计量同源。
2. 阶段二：CBA用户数据目录全局规则、最近.git标记到有效工作目录的项目祖先链、每目录override优先、来源与作用域、项目共享32KiB预算与明确截断提示；读取规则不能扩大工作区写权限。子方继承父方全局快照，项目规则按自己的环境加载。

两阶段已完成并集中轻量复核。Session快照生命周期保留，不在Turn/Step期间增加文件I/O；无全仓扫描或工具访问目录自动注入。本轮不读取真实Codex个人配置，不照搬完整WorldState/provider框架、无界全局读取、last-good静默保留或按环境跳过项目读取错误。

阶段一定向15项通过（5项协议/容量/压缩器、7项根规则库、3项应用）；阶段二发现9项、库集成9项、应用与界面4项通过。集中轻量复核发现父小快照之后新建/恢复子方的截断诊断未回流，已用fakeHTTP链路取得红测并修正；2项回归通过，创建/恢复结果附有界`instruction_truncation`，不新增UI状态或读盘。

最终在独立临时`LOCALAPPDATA`下运行`cargo test --offline --no-fail-fast -- --test-threads=1`：54组、1156通过、0失败、30项既有忽略。`cargo fmt`、差异检查和本地文档链接检查通过。`scripts/dev-install.ps1 -NoPathUpdate`已完成debug应用及MXC helper构建安装，未修改PATH。没有运行真实模型验收，不把协议/确定性测试等同任务遵守或业务验收。

### 前片根目录规则交付（0b0a171，初版边界已由本轮替换）

前片按用户当时选择仅自动加载绑定根`AGENTS.md`：单文件32KiB有界读取、缺失无规则、其余读取错误明确失败；Session固定快照，装配时重新读取，当时不向根外查找、不放History、不热更新。本轮已扩展来源并调整项目预算，当前语义以[项目规则契约](contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)为准，以下保留前片交付证据而非当前限制。

装配期规则读取是受当前仓库权限约束的宿主配置快照，不创建ToolCall/Worker；每Turn强制重读会阻断长命令期间的poll/stop，因此本片不引入该路径。根规则不授予额外权限，现有Worker独占边界保持。

库层及应用接入均先取得行为红测，再实现并验证。新增7项库回归与3项应用回归全部通过，覆盖根内范围、无文件/库显式启用、读取错误、权限变更、容量准入、Session快照、恢复/子方读取新版及压缩保留。项目规则独立于权限说明和History，父子包装均转发，旧文件级resume同步接入；读取失败有简繁英提示。

最终`cargo test --offline --no-fail-fast -- --test-threads=1`在独立临时`LOCALAPPDATA`下53组、1134通过、0失败、30项既有忽略；`cargo fmt`、差异和新增文档本地链接检查通过。集中轻量复核无实质阻塞；`scripts/dev-install.ps1 -NoPathUpdate`已完成debug应用及MXC helper构建安装，未修改PATH。

真实模型是否遵守项目约定须单独体验，不以文本注入成功代替。可在目标工作区根规则写入明确约定，新开会话执行一个小任务，核对修改和交付是否遵守；修改规则后须重新装配Session，不把当前Session旧快照视为热更新失败。

### 编码 Agent 精修第1项：默认行为与系统提示词

用户确认从只读理解实践转向通用编码 Agent，按四项顺序精修；本轮实施第1项。不提供旧只读定位与编码定位的双模式，不新增 Plan 状态机。读取工具职责、宿主只读/deny 规则及库默认只读构造保留，权限不因定位或提示词变化而扩大。

`src/prompts/coding.md`与压缩提示词同目录，以`include_str!`编译时嵌入，修改后重新构建安装。普通请求、显式Skills准备和压缩后容量检查统一使用`model_instructions`；工具上下文累加编辑与命令说明，避免编辑分支遮蔽命令约束。

三处回归均已先复现失败再修正：编辑与命令说明共存、显式Skill容量检查包含工具上下文、压缩候选容量检查包含工具上下文。两项写死旧提示长度的容量测试改为初始请求大小加固定余量，仍验证工具输出后超限与压缩后仍超限。

最终`cargo test --offline --no-fail-fast -- --test-threads=1`：52组、1124通过、0失败、30项既有忽略；`cargo fmt`及差异检查通过。初次默认日志目录不可写使3项CLI断言失败；独立临时`LOCALAPPDATA`下13项CLI及最终全库回归通过，没有改动日志实现或放宽断言。临时环境仅用于测试进程，不改本机应用配置。

`scripts/dev-install.ps1 -NoPathUpdate`已完成debug应用及MXC helper构建安装，未修改PATH。已完成集中轻量复核，无实质阻塞。尚未使用真实模型验收新提示下的小bug、小功能及暂不修改场景；不把模型指令、运行时Turn完成或脚本化测试视为业务验收。

此前多Agent编码第4项技术、真实体验与理解复核已闭环，见[Closed](archive/closed/README.md)及[体验与收口](archive/2026-11-03-multi-agent-coding-experience.md)。本轮不重开原验收，也不自动启动其余延期工作。

## Deferred

延期主题的内容、延期理由与重新启动条件统一见 [DEFERRED.md](DEFERRED.md)；Skills 的 7 项明细见 [SKILLS_DEFERRED.md](SKILLS_DEFERRED.md)。满足启动条件只表示可以提议启动，不自动构成实施授权；本文不复制明细。

## Closed

已关闭事项的收口摘要与证据入口见 [archive/closed/README.md](archive/closed/README.md)；历史记录按 [Archive](archive/README.md) 索引追溯，不据此重新开启工作。

实验来源见[PRACTICE_PLAN](PRACTICE_PLAN.md)。新主题须由用户明确选择后进入Active。
