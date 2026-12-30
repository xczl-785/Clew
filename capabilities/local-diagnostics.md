# Local Diagnostics

## 入口与责任

业务 CLI 默认初始化本地日志；`--log-filter` 命令前缀及 `CLEW_LOG` 控制本次进程过滤，`logs` 只读查询最近完成运行的健康摘要。操作见[日志使用](../docs/guides/LOGGING.md)。本能力独立于界面反馈。

`LocalDataRoot`统一用户主目录下的`~/.clew`布局，配置/会话/日志由组合入口注入；不自动查找旧平台目录。显式配置及其sidecar、SIWC身份目录仍跟随所选配置。一次性搬移使用独立维护脚本，运行时没有兼容分支。

## 行为规则

运行日志仅供排障，不参与 History、Thread 恢复或控制决策。下表规定记录责任，[实际覆盖地图](#实际覆盖地图)给出实现及验证入口。事件顺序见[观测契约](../docs/contracts/OBSERVABILITY_CONTRACT.md)。

### 记录责任和接入地图

| 所有者 | 必须留下的事实 | 关联与频次 |
| --- | --- | --- |
| 应用组合根 | 启动、完成/失败、配置加载阶段 | 每次进程一次运行 ID；每次独立操作一个 operation_id |
| 配置/凭据/认证 owner | 加载、提交、拒绝、授权/刷新终态 | 操作开始/结束，安全原因码；不记录值、地址、账号或 token |
| 模型目录/切换 owner | 查询终态、候选装配、接受/拒绝、回退 | operation_id；后台任务自行收口，过期结果明确记录丢弃 |
| Agent | Turn/Step、实际请求尝试、重试、工具、压缩、终态 | 复用 Trace 的 Thread/Session/Turn/Step/Call/sequence；每次真实转换一次 |
| Model adapter | 协议/HTTP/传输失败分类 | 当前请求尝试；不重复正文、请求或完整错误对象 |
| 工具执行域 | 实际开始、实际退出、取消等待、迟到结果 | 原 Call/Session；不能把等待终止当作底层退出 |
| 持久化/会话 owner | 提交、打开、恢复修复、删除/重命名结果 | 原 Thread/操作；记录阶段和分类，不输出路径正文 |

正常示例：application_started → turn_started → model_requested → tool_started/finished → history_committed → model_requested → turn_completed → application_finished。失败示例：model_requested → model_failed → retry_scheduled → retry_started → model_failed → turn_failed。取消示例：turn_started → tool_started → cancellation_requested → turn_cancelled → tool_late_completion；后者保持旧身份，不能关联到新 Turn。

ERROR 表示最终操作失败/关键能力不可用；WARN 表示异常、降级或重试；INFO 表示关键事实与用户取消；DEBUG 表示决策依据；TRACE 表示定向结构细节。工具失败不自动等于 Turn 失败，Harness Trace 不等于 TRACE 级别。底层记原因，上层记决定，不逐层复制同一错误。

不记录逐 token/chunk、逐文件内容或 TUI 空轮询。请求/工具每次尝试记开始和结束及耗时，长等待阈值一次通知。重复后台异常需要按原因及任务聚合，候选窗口 30 秒，不合并独立操作终态。墙钟给时间戳，单调时钟给耗时。

### Responses失败诊断

普通 API、Custom Responses 与 SIWC 共用 `src/model/responses_diagnostics.rs`，保持适配器现有的协议接受、错误分类及重试决定。默认WARN记录固定失败阶段、拒绝原因、白名单事件类型和终态摘要；服务failed/incomplete/error使用responses_service_failure，其他协议/历史准入失败使用responses_protocol_failure。stream_event携带本次流内单调事件序号，request_projection、sse_decode、final_admission和stream_finish亦可定位；关联身份沿既有请求attempt跨度继承。

DEBUG 通过 `responses_request_shape` 和 `responses_failure_details` 按需记录每次实际请求的输入类型计数和数值max_output_tokens，以及失败时固定字段存在性/JSON类型、输出/思考token数；数值通过 `as_u64` 读取，未报告时保持缺失，关闭DEBUG不扫描请求以生成摘要。不记录正常流逐token/chunk。reason/status/incomplete/error code/type及事件名均来自固定白名单，任意服务字段值、消息正文、思考、密文、凭据和未知键名不得透传。该诊断长期保留，不跟随单次事故删除。

### 字段与安全

每行 UTF-8 JSON：timestamp_ms、run_id、level、target、fields。fields 采用 `logging::allowed` 的固定允许列表：事件名、生命周期/操作 ID、阶段、原因/结果分类、数值统计。嵌套操作由投影层自动补 `parent_operation_id`，避免新操作覆盖父操作后失去关联。字符串最多 256 字节；整条最多 16 KiB。所有级别均排除正文、提示、思考、工具参数/结果、凭据、授权 URL、完整路径和任意对象 Debug/Display。不得把未经审查的字符串放进允许字段；允许字段名不是内容脱敏器。

subscriber 不格式化 Debug/Display 字段，不接收第三方 target（包括用户设置全局 TRACE 时），不序列化整个 RunObservation。新增字段先审查内容来源，再扩展允许列表。异步任务显式传播 span，线程显式携带 dispatcher/span 或领域身份。

过滤只决定哪些事件落盘，安全身份 span 的采集独立于事件级别；选择 WARN/ERROR 或仅某模块 ERROR 时，保留下来的失败仍携带原操作及 Thread/Session/Turn/attempt 字段。超出 256 字节的字段不投影，整条超限才累计 oversized。

### 开启和路径

默认 `clew=info`。全局命令前缀 `--log-filter <filter>` 优先于 `CLEW_LOG`，再到默认值。无配置文件内过滤项；不依赖可能损坏的配置启动日志。DEBUG/TRACE 只由显式过滤开启，普通 ERROR 不升级；与 `--debug-compact` 独立。非法过滤使本次日志不可用并显示安全原因，业务仍运行。

`LocalDataRoot::logs_dir()` 派生目录；当前不提供公开日志路径/数据根覆盖参数。测试和内部调用可注入根。创建前解析已有祖先及符号链接并核对目标仓库，创建后复验；失败不回退工作目录。恢复命令先只读识别其仓库，无法确定边界时停用日志而非冒险写入。遵守现有路径模型：不防御其他进程在校验与打开之间恶意替换目录的 TOCTOU。

非法命令或不存在的仓库导致无法确定日志授权范围时，仅跳过日志并保留原 CLI 错误文本；这与已知合法范围内的日志目录/存储初始化故障不同，后者继续显示日志不可用提示。

业务命令走共同初始化/退出入口。正常日志不写 stdout/stderr；初始化失败在 TUI 启动前报告，运行期问题在退出恢复终端后摘要。`logs` 是只读例外：返回默认目录、该环境/参数选择的过滤配置，以及最近 20 次已完成运行的健康摘要，不创建自身日志。跳过活跃文件，不声称查询正在运行的 TUI；没有退出摘要表示证据缺失，不能解释为健康。

### 资源、保留与失败

- 每运行独立文件，20 MiB 或 UTC 跨天轮转；每条完整写入一行。
- 保留 14 天，受管理文件共享总量 500 MiB。启动、轮转和运行中每小时清理过期文件；追加前检查共享预算，必要时回收最旧的已关闭文件。活跃文件不可回收，预算无法满足时停止本次写入，后续重试；不是允许无限增长的软目标。
- 文件使用独占生命周期锁；永久目录维护锁协调创建/预算/删除。未知文件、目录和符号链接不清理。仅识别专用严格文件名的常规文件。进程死亡由操作系统释放锁。
- 队列最多 1024 条，每条最多 16 KiB，队列载荷上限约 16 MiB（另有对象及瞬时序列化开销）。生产者 try_send 不等待磁盘；满队列计 dropped，不承诺 ERROR 永不丢。
- 正常锁竞争与 I/O 失败分开：初始化最多 250ms 短时重试；后台保留当前条并最多重试 250ms，其间新记录留在有界队列。竞争计 contention_retries，超过期限的当前条计 contention_dropped，不触发磁盘失败退避。
- 真实写入失败计 write_failures 并置 degraded，至少 1 秒后允许下一次写入探测；退避期记录计 dropped。成功写入清除 degraded。清理失败单独累计 maintenance_failures。无递归日志。
- 正常退出排空队列并 flush，排空预算 2 秒，剩余可枚举队列计 dropped。guard 至多等待后台线程 3 秒；若底层系统调用未返回，不继续 join，报告 shutdown_timeout，尾部及健康摘要可能缺失。此时不伪造已写入或精确丢失数。
- 后台在正常结束直接写 logging_health，绕过业务过滤（包括 off），包含写入、丢弃、竞争及故障计数；写摘要失败仍通过退出后的安全提示可见。强杀/掉电可丢尾部，不提供审计级持久性。日志状态不可改变业务结果。

### 库与实现边界

采用 tracing 0.1 / tracing-subscriber 0.3：它们拥有事件/span/过滤机制；专用 Layer 只做允许字段投影与有界队列投递。标准库文件锁与本地 Store 只拥有本工程的文件预算/轮转/清理。未引入通用日志 facade 或远端平台。

tracing-appender 的后台队列与时间轮转可用，但不能直接表达这里的大小+时间、共享容量拒写、活跃文件保护和独立写失败计数。其他按大小轮转库仍需相同应用协调，额外组合层不能替代此政策。因此本版用标准库 sync_channel/专用后台 Store，保留有限可解释结构。参考：[Layer](https://docs.rs/tracing-subscriber/0.3.23/tracing_subscriber/layer/trait.Layer.html)、[tracing-appender](https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html)。

[flexi_logger Criterion](https://docs.rs/flexi_logger/latest/flexi_logger/enum.Criterion.html) 已提供 AgeOrSize，[Cleanup](https://docs.rs/flexi_logger/latest/flexi_logger/enum.Cleanup.html) 提供按天/文件数保留，但仍需外部共享总字节预算与活跃锁协调。[file-rotate](https://docs.rs/file-rotate/latest/file_rotate/) 的 Bytes 模式会拆分一次写入，BytesSurpassed 可避免该行为但仍缺上述应用政策。这是组合复杂度取舍，并非这些库绝对不能满足需求。

## 实际覆盖地图

| 领域 | 实现与记录内容 | 证据 |
| --- | --- | --- |
| 应用入口 | main 初始化、命令操作跨度、启动/终态；配置错误仍留安全阶段记录 | `tests/logging_cli.rs` 的配置路径、坏配置、仓库只读保护与 stdout 隔离 |
| Harness | `src/agent/diagnostics.rs` 明确匹配 TraceEvent；Turn/Step/attempt、重试、取消、工具、压缩及终态；DEBUG 容量与调度判断 | `tests/core_logging.rs` 实际 JSONL；正常/重试/流失败/压缩/取消与敏感标记缺席 |
| 模型故障 | ModelError 静态 kind/reason、HTTP状态/传输分类；不输出 diagnostic | 同上及现有模型协议回归 |
| Responses共享诊断 | API/Custom/SIWC失败阶段、固定原因/终态、流序号；DEBUG请求计数和失败结构/数值用量 | `src/model/responses_diagnostics.rs`白名单测试、生产HTTP失败阶段测试及logging数值投影测试；入口为Responses与SIWC适配器 |
| 工具线程 | `tools/execution.rs` 原 dispatcher/span 传入后台，实际退出与等待取消分离；迟到结果保留旧 Session/Call | 核心日志集成与 bounded parallel / cancellation 回归 |
| Thread 与会话 | 提交阶段、打开/失败、恢复修复；catalog 创建/重命名/删除，拒绝与实际 I/O 失败区分 | 核心日志集成、conversation_catalog 测试 |
| 配置 | 显式加载、保存、恢复终态；poll 不逐帧记录，只记录版本/错误变化；DEBUG 提交检查 | config_store 测试及 `polling_logs_only_configuration_state_changes` |
| 模型切换 | 候选拒绝、同 Thread 准备、旧选择回退、双重失败、会话切换 | `selection_diagnostics` 及 model_runtime 回归 |
| 目录/探针 | 请求开始终态、HTTP类别、采纳/取消/过期丢弃，后台保存原操作 span | model_catalog / model_management 回归 |
| 认证 | 登录/取消/断连，token 缓存 DEBUG 判断与真实刷新开始终态；账号列表失败首次+30秒聚合、恢复 | siwc_auth 16 项与 siwc_management 3 项离线回归 |
| 日志基础 | 允许字段、禁 Debug/Display 与第三方、父操作关联、有界队列、真实 worker 竞争重试、轮转清理、失败恢复、只读健康查询 | `src/logging/tests.rs` / `src/logging/storage.rs`、CLI 子进程测试 |

证据：`model::production::tests::openai_responses_failures_log_stage_terminal_reason_and_safe_debug_details`验证实际HTTP的未完成、服务失败、未知事件、最终准入和EOF诊断及敏感内容隔离；`model::responses_diagnostics::tests`验证严格白名单和类型摘要；`logging::tests::responses_numeric_details_survive_safe_projection_only_when_debug_enabled`验证落盘过滤、数值字段及attempt/Thread关联。旧SIWC temporary诊断已迁入公共模块；历史故障的具体服务端根因仍由Deferred维护，日志补齐不等同于根因修复。

## 已知边界与变更影响

- 不提供远端上传、运行时限时 debug、失败前环形缓冲；本次日志失败后无法补回此前未采集细节。
- `logs` 查询已结束运行，跳过活跃文件；未实现跨进程在线健康监控。强杀/掉电/日志系统自身失败可缺摘要。
- 单次追加在后台扫描目录核算共享预算；大量小文件会增加 I/O，生产者仍通过有界队列隔离，满队列会丢记录。
- 测试覆盖真实文件写失败和恢复，未模拟磁盘部分写入后掉电；正常 flush 不承诺审计持久性。
- 默认路径解析在不同平台采用注入环境单测；本轮实际进程、锁和存储验证在 Windows，其他平台仍需当地运行验证。
- 修改日志字段需同时检查允许列表、数据源和核心集成敏感标记；修改路径需回归显式配置/SIWC身份/仓库只读；修改异步装配需回归旧任务迟到关联。

复跑入口为 `cargo test --lib logging::`、`cargo test --test logging_cli --test core_logging`。
