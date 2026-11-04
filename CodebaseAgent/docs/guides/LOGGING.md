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

按run_id选择文件，再用fields中operation_id或Thread/Session/Turn/Step/Call身份关联。事件覆盖与诊断限制见[本地诊断能力](../capabilities/local-diagnostics.md)。日志不保存原始响应或任意底层diagnostic。GPT账号协议错误先查`temporary_siwc_protocol_failure`的stage/reason/kind/result/sequence，并关联`temporary_siwc_request_shape`；它们默认INFO过滤即可保留，具体未决问题及移除条件见[DEFERRED](../DEFERRED.md#gpt账号偶发responses未知事件拒绝)。若仍是未映射原因，再针对缺口补证据，不直接重复真实模型探测。日志不替代Thread文件，不用于恢复。

`logs` 的 `completed_runs` 列出最近 20 次已结束运行（按 run_id 去重），查询不创建新日志。当前活动文件会被跳过；该命令不是在线监控另一 TUI。每次正常退出直接记录 `logging_health`，即使 `--log-filter off` 也保留健康摘要。没有摘要可能是强杀、写入失败或退出超时，不能当作零故障。

计数区分：`dropped` 是队列满/失败退避/退出预算不足；`contention_retries` 是正常短暂锁竞争；`contention_dropped` 是竞争超时丢弃；`write_failures` 是实际写入问题；`maintenance_failures` 是清理问题；`oversized` 是记录体积超限。`written` 不包括健康摘要自身。

普通命令运行中不向终端刷日志；初始化失败会在启动前提示，运行期间问题在退出后摘要。队列排空最多 2 秒，后台结束最多等待 3 秒，超时会提示尾部及健康摘要可能不可用。主流程继续，诊断可能不完整。目录落入绑定仓库时拒绝写入；不会回退当前目录。详细规则见[日志契约](../contracts/LOGGING_CONTRACT.md)。
