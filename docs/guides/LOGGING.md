# 本地日志使用

默认启动即写本地 JSONL 日志，位置由 LocalDataRoot 派生（Windows：`%LOCALAPPDATA%\CodebaseAgent\logs`）。每个进程独立 run_id，20 MiB 或 UTC 跨天轮转；14 天保留、500 MiB 共享预算，只回收已关闭日志。

安装与更新使用[README 的构建并安装主入口](../../README.md#构建并安装日常开发主入口)，以下命令可在任意目录调用。

```powershell
# 只读查看日志路径、过滤规则和最近完成运行的健康计数
codebase-agent logs

# 仅这次进程提高应用模块详细度；全局前缀放在业务命令之前
codebase-agent --log-filter 'codebase_agent=info,codebase_agent::agent=debug' --repo D:\Code\Target

# 环境变量同样仅在启动时读取，显式参数优先
$env:CODEBASE_AGENT_LOG = 'codebase_agent=debug'
```

INFO/WARN/ERROR 默认开启；DEBUG 不由错误自动触发，与 `--debug-compact` 无关。过滤使用 tracing EnvFilter 语法，第三方 target 始终关闭，TRACE 也不解禁正文/凭据。日志选项只作为命令前缀识别，不从问题正文中提取。

按run_id选择文件，再用fields中operation_id或Thread/Session/Turn/Step/Call/attempt身份关联。事件覆盖与诊断限制见[本地诊断能力](../capabilities/local-diagnostics.md)。普通API和SIWC共用正式Responses诊断：默认WARN查`responses_protocol_failure`及`responses_service_failure`，包括stage/reason/kind/result/sequence；后者能区分failed、incomplete和error终态，result保留白名单状态、未完成原因和错误code/type，未知值只记固定unknown类别。

需核对预算或结构时，以`codebase-agent --log-filter 'codebase_agent=info,codebase_agent::model::responses_diagnostics=debug' --repo <项目目录>`启动新进程。DEBUG增加每次实际请求一条`responses_request_shape`（条目计数与可选max_output_tokens）及失败时的`responses_failure_details`（固定字段类型、可选output_tokens/reasoning_tokens等）；缺失数值不伪造为零。不会记录正常流的逐事件/token/chunk，不保存请求/回复正文、思考、密文、凭据或任意底层diagnostic。未知分支应先补安全证据再复现，不直接放宽协议。日志不替代Thread文件，不用于恢复。旧安装版的`temporary_siwc_*`事件是历史命名，当前公共诊断不再由临时排障项控制删除。

`logs` 的 `completed_runs` 列出最近 20 次已结束运行（按 run_id 去重），查询不创建新日志。当前活动文件会被跳过；该命令不是在线监控另一 TUI。每次正常退出直接记录 `logging_health`，即使 `--log-filter off` 也保留健康摘要。没有摘要可能是强杀、写入失败或退出超时，不能当作零故障。

计数区分：`dropped` 是队列满/失败退避/退出预算不足；`contention_retries` 是正常短暂锁竞争；`contention_dropped` 是竞争超时丢弃；`write_failures` 是实际写入问题；`maintenance_failures` 是清理问题；`oversized` 是记录体积超限。`written` 不包括健康摘要自身。

普通命令运行中不向终端刷日志；初始化失败会在启动前提示，运行期间问题在退出后摘要。队列排空最多 2 秒，后台结束最多等待 3 秒，超时会提示尾部及健康摘要可能不可用。主流程继续，诊断可能不完整。目录落入绑定仓库时拒绝写入；不会回退当前目录。详细规则见[日志契约](../contracts/LOGGING_CONTRACT.md)。

若reason为`completed output changed finalized native item: <固定字段标识>`，表示已观察到的output_item.done与response.completed输出项不一致；例如encrypted_content或content.text只说明哪个字段不同，不含字段值。phase_presence表示字段存在性不同，other_fields表示非白名单差异。该诊断不会使不一致响应被接受。
