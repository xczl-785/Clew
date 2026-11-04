# Local Diagnostics

## 入口与责任

业务 CLI 默认初始化本地日志；`--log-filter` 命令前缀及 `CODEBASE_AGENT_LOG` 控制本次进程过滤，`logs` 只读查询最近完成运行的健康摘要。操作见[日志使用](../guides/LOGGING.md)，稳定边界见[日志契约](../contracts/LOGGING_CONTRACT.md)。本能力独立于界面反馈。

`LocalDataRoot` 统一平台根和默认布局，配置/会话/日志由组合入口注入；显式配置、其 sidecar 和 SIWC 身份位置保持兼容，不迁移旧数据。

## 实际覆盖地图

| 领域 | 实现与记录内容 | 证据 |
| --- | --- | --- |
| 应用入口 | main 初始化、命令操作跨度、启动/终态；配置错误仍留安全阶段记录 | `tests/logging_cli.rs` 的配置路径、坏配置、仓库只读保护与 stdout 隔离 |
| Harness | `src/agent/diagnostics.rs` 明确匹配 TraceEvent；Turn/Step/attempt、重试、取消、工具、压缩及终态；DEBUG 容量与调度判断 | `tests/core_logging.rs` 实际 JSONL；正常/重试/流失败/压缩/取消与敏感标记缺席 |
| 模型故障 | ModelError 静态 kind/reason、HTTP状态/传输分类；不输出 diagnostic | 同上及现有模型协议回归 |
| SIWC协议诊断 | 请求input结构计数；失败阶段、静态原因、受限事件类型、事件序号及固定字段的类型/存在性 | `src/model/siwc/diagnostics.rs` 的 `diagnostics_only_accept_exact_static_labels`、`event_shape_preserves_types_without_provider_values_or_unknown_keys`；调用入口为 `siwc.rs` 与 `siwc/stream.rs` |
| 工具线程 | `tools/execution.rs` 原 dispatcher/span 传入后台，实际退出与等待取消分离；迟到结果保留旧 Session/Call | 核心日志集成与 bounded parallel / cancellation 回归 |
| Thread 与会话 | 提交阶段、打开/失败、恢复修复；catalog 创建/重命名/删除，拒绝与实际 I/O 失败区分 | 核心日志集成、conversation_catalog 测试 |
| 配置 | 显式加载、保存、恢复终态；poll 不逐帧记录，只记录版本/错误变化；DEBUG 提交检查 | config_store 测试及 `polling_logs_only_configuration_state_changes` |
| 模型切换 | 候选拒绝、同 Thread 准备、旧选择回退、双重失败、会话切换 | `selection_diagnostics` 及 model_runtime 回归 |
| 目录/探针 | 请求开始终态、HTTP类别、采纳/取消/过期丢弃，后台保存原操作 span | model_catalog / model_management 回归 |
| 认证 | 登录/取消/断连，token 缓存 DEBUG 判断与真实刷新开始终态；账号列表失败首次+30秒聚合、恢复 | siwc_auth 16 项与 siwc_management 3 项离线回归 |
| 日志基础 | 允许字段、禁 Debug/Display 与第三方、父操作关联、有界队列、真实 worker 竞争重试、轮转清理、失败恢复、只读健康查询 | `src/logging/tests.rs` / `src/logging/storage.rs`、CLI 子进程测试 |

关键链路事件是 INFO/WARN/ERROR；DEBUG 增加容量、选择/缓存/提交依据。全体系覆盖关键边界，不逐函数或逐协议包记录。

SIWC诊断沿用同一过滤、后台队列、轮转与清理机制：每次实际模型请求记录一条INFO `temporary_siwc_request_shape`，指定协议失败路径记录WARN `temporary_siwc_protocol_failure`，不逐token或正常流事件记录。前者只统计输入角色、推理、工具调用/结果和携带ID的条目数量；后者不复制原始错误文本，只接受静态原因映射。未知事件类型仅在不超过96字节、由点分隔的非空小写ASCII字母/数字/下划线标识段组成时保留，否则记录固定占位类别；结构摘要只列固定字段的存在性与JSON类型，不含字段值、未知键名、正文或凭据。事件类型被记录不代表协议接受它，既有校验和失败行为不变。该诊断用于[DEFERRED中的延期排查](../DEFERRED.md)，保留和移除条件由该延期项管理；不将已定位失败分支等同于已修复根因。

## 已知边界与变更影响

- 不提供远端上传、运行时限时 debug、失败前环形缓冲；本次日志失败后无法补回此前未采集细节。
- `logs` 查询已结束运行，跳过活跃文件；未实现跨进程在线健康监控。强杀/掉电/日志系统自身失败可缺摘要。
- 单次追加在后台扫描目录核算共享预算；大量小文件会增加 I/O，生产者仍通过有界队列隔离，满队列会丢记录。
- 测试覆盖真实文件写失败和恢复，未模拟磁盘部分写入后掉电；正常 flush 不承诺审计持久性。
- 默认路径解析在不同平台采用注入环境单测；本轮实际进程、锁和存储验证在 Windows，其他平台仍需当地运行验证。
- 修改日志字段需同时检查允许列表、数据源和核心集成敏感标记；修改路径需回归显式配置/SIWC身份/仓库只读；修改异步装配需回归旧任务迟到关联。

日志 24 项、数据根 3 项及相关 CLI/核心集成已验证；该交付阶段全库回归为 652 通过、0 失败、7 忽略，不表示当前最新结果。分阶段证据与本地输出限制见[交付记录](../archive/2026-10-16-diagnostics-ui-and-chat-closure.md)。复跑入口为 `cargo test --lib logging::`、`cargo test --test logging_cli --test core_logging`；本能力文件不表示用户已经验收。
