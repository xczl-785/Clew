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

## 桌面浏览器收起后观察为空（按需）

只在复现时给 Electron 增加 `--cba-browser-preview-diagnostics`。它与 Rust 日志和 `CODEBASE_AGENT_LOG` 无关。关闭当前桌面应用后，在这次要测试的同版 `CodebaseAgent\desktop` 开 PowerShell：

```powershell
npm.cmd run sidecar
npm.cmd run build
$log = Join-Path $env:TEMP 'cba-browser-preview-diagnostics.log'
npm.cmd run start -- --cba-browser-preview-diagnostics |
    Where-Object { $_ -cmatch '^CBA_BROWSER_PREVIEW ' } |
    Tee-Object -FilePath $log
```

在**同一个浏览器标签**对照正常、收起、恢复三次观察，不刷新也不切标签。若复现的是系统最小化，不需要在最小化后打字：先在正常窗口发一条任务，例如「隔数秒观察同一测试页三次，每次说明有无文字和控件，不刷新或切标签」，在这轮仍运行时收起、等下一次观察，再恢复复测。完成后关闭本次应用；需要排查时只提供这份专用记录，不用发送普通日志或会话。平常启动不加参数即可关闭；临时文件由命令主动创建，按需手动删。应用不自动建文件、发送记录或补录开关前的事件。

- `window` 记录 Electron 实际发出的显示、隐藏、最小化和恢复事件；平台不发某个事件时仍可看 `observe` 上的宿主可见/最小化快照。`surface.presented` 只是该浏览器表面是否正在被工作台请求呈现，关右栏、切标签、其他画面遮挡都可能撤回呈现，不靠此字段猜用户操作。它与 `attached`（已挂进宿主）和 `viewVisible`（原生 View 的可见属性）不同；View 属性为真不代表最小化时屏幕上仍看得到。
- 同一进程用匿名序号关联标签/Guest；`document` 是标签内主文档修订，另有 `same_document` 事件。尺寸是以 64 像素分档的上界，`2048` 也包含更大尺寸；renderer 与 Guest DOM 的单位为 CSS 像素，Electron View 为 DIP。不记录坐标、显示缩放或原始标识。
- `observe` 给固定状态、宿主派发时快照、本次固定 DOM 程序的就绪/可见性与已扫描、返回项数量。没有到该阶段时相关字段缺失，不等于零；`observed` 且数量为 0 是工具真实返回的空结果。状态不是额外授权或成功证明。

每次进程最多 256 行，到限写 `capture_limit` 并停止；管道写入受阻可丢行。没有页面地址、端口、标题、正文、输入、路径、凭据、会话真实标识或截图。记录只用于诊断，不影响展示、执行、权限、Stop 或工具回执。
