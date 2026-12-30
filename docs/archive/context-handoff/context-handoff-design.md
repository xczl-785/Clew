# 同一会话跨模型续接：代码与架构方案

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

本文是渐进实施的设计依据，不是已验证能力；当前阶段归[STATUS](../../STATUS.md)，外部证据归[调研](context-handoff-research.md)。目标是同一 Thread 保留既有交流与工具事实，按下一模型继续工作；这是能力变更，不能仅称为行为不变的重构。

## 已明确的工作方式

接收响应时转换并接受历史事实，每次发送时生成目标请求。切换改变目标选择，不批量改写旧消息、不新增摘要、不依赖旧模型再调用。持久日志、运行态 History、请求表示各有所有者。现有“空闲时切换、同 Thread 新 Session、复用工具执行域、Turn 内冻结模型”的生命周期继续适用。

## 代码事实及判断

| 位置 | 目前职责与行为 | 架构判断 |
| --- | --- | --- |
| src/history/mod.rs | HistoryEntry 保存用户/助手、FunctionCallBatch、实际 Output；AssistantState 保存 Chat 文字思考或 Responses 状态 | 已有统一历史主干，无需另建会话数据库或第二份历史 |
| src/history/responses.rs | ResponsesReplyState 保存有序原始 output、连接/端点/模型作用域；校验原生字段和调用一致性；text() 按最终回答规则取文字 | 原生事实已保存充分；text() 是最终交付视图，不能承担跨模型全文提取 |
| src/model/responses_state.rs | accept/normalize 校验完整回复；replay 同时检查因果、来源兼容并生成原生 input | 接收与回放应继续分开；回放目前把原生复用限制施加于整段历史 |
| src/model/reasoning.rs:247 | 拒绝 Responses、异方言和缺少必需 reasoning 的旧历史 | 原因是直接回传能力有限，并非源历史损坏；需由目标投影策略替代这部分全局拒绝 |
| src/model/chat.rs:65、responses.rs:12 | Chat 从 History 转 genai 类型；普通 Responses 再借 Chat 中间类型编码 | 通用事实不应必须经过 Chat 表达才到 Responses；现成工具编码可复用 |
| src/model/configured.rs、production.rs | Custom/SDK 采样前再次校验；按既定协议构造请求 | SDK/Custom 应共用协议投影，不能各实现一套切换规则 |
| src/model/siwc.rs:190 | 通过 replay_responses_history 构造有序 input；身份认证/请求选项独立 | SIWC 保留认证和原生接收能力，发送侧允许逐条选择原生或可移植表示 |
| src/model_runtime.rs:744 | SessionFactory 恢复后预检，失败保留结构化错误，运行时负责回退 | 保留预检与回退，预检改用实际发送采用的同一投影规则 |
| JsonlThreadStore / Agent | 持久接受、恢复、工具执行、容量控制 | 不承担目标协议转换；其事实与因果校验不能随发送兼容一起放宽 |

协议选择本来就有：SDK 通过 SdkProvider::protocol，Custom 通过 ConfiguredModelConfig.protocol，SIWC 固定 Responses。无需自动探测接口，也无需每个模型组合建立转换器。

## 推荐责任划分

在现有 model 模块内集中请求投影职责，建议以 `history_projection` 命名；它是无 I/O、无持久副作用的转换模块，不是新的运行时服务或可注册插件系统。

数据流：

```text
模型响应 → 现有解析/完整性校验 → 原子接受历史 → JSONL
                                                ↓ 恢复
                                      History / ModelRequest
                                                ↓
                         目标描述 + 历史投影（临时、有序）
                                    ↙                     ↘
                           Chat 编码                   Responses 编码
                                    ↘                     ↙
                              现有认证、传输和响应处理
```

建议内部类型只表达当前真实变化维度：

- TargetHistoryPolicy：目标协议、明文 reasoning 策略、是否具有原生 Responses 回放能力及其 scope。由已冻结配置产生，不含可持久化密钥，不按模型名字猜协议。
- ProjectedHistory：有序用户/助手内容、工具调用/结果及可复用原生段。仅在 model 内短期存在，不实现持久化，不复用 HistoryEntry 来伪装新事实。
- Assistant 内容保留可读思考与普通文字的类别和顺序；工具关联使用恢复后 History 的领域 CallId，再由编码器生成 wire ID。原生段引用已验证的 ResponsesReplyState，不能成为第二套调用事实。

这些是职责草案，具体 Rust 名称可在实施时收敛。保持 enum/结构体与普通转换函数的表达，使用现有 Model trait 作为外部边界，不增加 provider 回调注册表。

### 不必先迁移整个持久格式

现有历史已保存普通文字、工具事实和受支持的完整 Responses output，可以从中构造临时语义视图。建议先保持当前 JSONL 形式，复用源状态校验，通过单一读取路径提取 Responses 中全部 message、summary/content 和调用顺序；已有 final_text/调用缓存仍与原件校验，不另存一套可独立修改的通用副本。

未来若新增协议导致现有结构确实无法保存必要事实，再扩展持久 schema；不能为追求所有记录形式完全一致先迁移全量历史。当前 Chat reasoning 是明文 dialect/content，没有可复用的密文证明；按已记录方言处理即可，不能从缺失来源猜出具体账号/模型。现有 Responses scope 继续负责其原生身份，新接入若需要原生状态，必须提供真实来源身份后才能复用。

## 每类内容如何处理

| 源内容 / 目标条件 | 推荐处理 | 保留边界 |
| --- | --- | --- |
| 用户、助手正文、过程文字 | 保留角色、文字和顺序；从 raw output 提取全部支持的 message，不仅 final_answer | 请求不改变 UI 最终交付规则，commentary 不成为最终回答 |
| 普通工具 Call / Output | 根据实际调用和输出编码目标消息，保留名称、参数、结果与配对 | 不执行旧调用；不把 native 和通用调用重复发送 |
| Responses 原生状态，目标支持且 scope 完全相同 | 复用已验证的有序原生段 | 不额外追加其文字副本，避免重复 |
| Responses 原生状态，目标不兼容或不具备原生能力 | 从原件提取可读内容和工具事实；密文、原生 item 身份留在原件 | 不能把省略密文称为目标获得完整思考 |
| 有明文 reasoning，目标当前会使用兼容 reasoning 字段 | 保留原文字进入目标请求字段；来源不回写 | 原生状态与明文思考不同，不能伪造签名 |
| 有明文 reasoning，目标没有可用字段，或Off/无工具请求不使用它 | 建议在 assistant 内容中以固定界定说明它是历史模型的思考/摘要资料，保留文字 | 这是本次采用的请求语义；不冒充最终答案或 developer 指令 |
| 目标要求字段，源历史确实没有 reasoning | 对已声明支持的兼容策略生成空字段；仅请求中存在 | 缺失与空串在历史中继续有别；实际目标端点需专项验证 |

不建议照搬 OpenCode 反向 Responses 直接丢掉异源可读 reasoning 的策略，因为用户已明确强调信息损失。以上“保留为助手历史资料”更符合目标，但必须通过实际请求和模型继续任务的效果验证，不能仅凭字段合法断言语义等价。

本轮只覆盖已有文本、本地函数工具和已接受的思考类型。未知原生项仍拒绝接收；媒体、托管工具和远端压缩继续按原边界延期。

## 既有逻辑如何处置

这些门禁都是真实可触发路径，不是死代码，不能直接删除。

| 逻辑 | 处置与接替者 |
| --- | --- |
| 接收时 completed/终态一致性、参数、命名空间、思考必需字段检查 | 保留。目标历史适配不授权接受缺陷响应；validate_received 不随 validate_history 一起放宽 |
| 持久化/恢复时源状态与正文/Call 一致性、顺序和引用校验 | 保留，继续由原事实所有者负责 |
| 原生 scope 一致性 | 保留为原生段复用条件；失败选择可移植路径，不据此拒绝全部历史 |
| 整段历史“含 Responses/异方言/无原生调用便拒绝” | 由投影后的目标表示校验接替；所有入口一起调整，避免选择成功而采样仍被旧检查挡住 |
| replay_responses_history 严格原生工具要求 | 抽出或保留严格原生段验证；目标 Responses 组装器增加通用 Call/Output 编码，不伪造旧 native item |
| Call/Output 完整、唯一与闭合检查 | 继续严格；恢复产生的结果未知 Output 沿现有事实规则处理，不由投影器自行补执行事实 |
| 模型选择安全原因码及真实回退反馈 | 保留传递链；文案和原因适用范围跟随新门禁调整，不保留错误的“所有异源都不可用”提示 |
| 本地摘要 checkpoint、Turn 冻结、工具资源所有权 | 保留。普通模型切换不新增 checkpoint |

## 必须一起闭合的边界

**预检与发送一致。** SessionFactory 的候选预检和 Configured/SDK/SIWC 的采样入口调用同一个历史投影规则。预检不联网；发送仍完整检查实际请求，不把预检成功当作服务端验收。

**工具 ID。** ProviderCallId 当前只保证批内唯一，持久引用跨 Session 有独立作用域。发送端映射以恢复后的领域关联为基础，调用/结果成对转换。通用段可生成确定性目标 ID；混合原生段时先检查冲突，不能只改结果侧或未经证明改写带原生状态的调用身份。碰撞时优先研究对相关原生段降为可移植表示；无法证明目标接受时明确失败，列入专项测试，不能承诺盲目拼接成功。

**容量一致。** 各 adapter 的 token 估算应基于其投影后的实际模型可见内容；新 Session 不沿用旧模型 usage 锚点。现有规范 ModelRequest 字节硬保护仍覆盖完整内部输入，保留其保守防护含义，不将它改称 wire 大小；投影可能膨胀的部分需在发送前有界检查。SIWC 现有按 wire 字节的保守估算不声称精确 token，不借本专题引入 tokenizer 项目。

**失败隔离。** 本地投影失败不改日志，不发布候选成功，沿用旧冻结配置回退；候选装配成功后的实际 HTTP 失败仍是新模型请求失败，不自动改写选择或向另一厂商重试。持久化失败继续停止当前 Session。

**切回与恢复。** A→B→A 后原 A 条目仍可按兼容 scope 复用原件，B 条目按可移植路径处理；重启从相同日志得出同样投影。已有本地摘要仍是当前上下文边界，不因切回自动越过摘要。

## 调整范围与验证切片

1. 建立统一的只读语义提取与目标投影，用构造历史验证正文、commentary、可读 reasoning、密文及多个工具项，先证明原件不变和内容不重复。
2. 接通 Chat、Responses-Off、SIWC 的双向编码及统一预检；SDK/Custom 复用同一协议规则，保留各自认证和请求参数行为。验证同源行为不回退、混合历史及调用 ID 冲突。
3. 接通容量估算、选择反馈与恢复，用同一 Thread 的 GPT/SIWC→DeepSeek→GPT/SIWC 和重启场景闭环。测试包括坏记录、未收口调用、投影失败、配置作用域改变、更小窗口和服务端拒绝。

实施阶段及验收细化到[渐进计划](context-handoff-plan.md)，实际进度只看STATUS。仍遵守当前不编译、不运行测试、不替换程序约束；实际运行验证安排不能从方案文档自行推定授权。

行为变更接受后需同步 MODEL_SERVICE_CONTRACT 的历史准入、双向协议回放和错误说明，PERSISTENCE_CONTRACT 的源事实/目标请求区别，ARCHITECTURE 的 model 投影职责。契约随对应实现切片同步；Capability 文档须区分源码完成和未执行的验证。

## 实施采用的语义

建议采用“现有持久事实 + model 内临时目标投影”，保留 SessionFactory/ModelRuntime 生命周期，不另建上下文迁移事务，不将数据格式改造当作前置。

用户授权渐进推进后采用的取舍是：异源可读思考在目标不支持时保留为助手资料，以及缺少 reasoning 时仅在目标请求补空字段。前者保护信息但改变目标的呈现方式；后者需要明确的协议兼容策略及端点验证。这两点与源事实真实性可以分开，不需要为了适配请求重写旧历史。
