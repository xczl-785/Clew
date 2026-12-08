# 长命令与续接：第一批技术交付

2026-11-03。[统一方案](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/coding-followups-plan.md)的第3项第一批；用户明确选择保留执行域独占。当前进度只看[STATUS](../STATUS.md)，现行语义见[权限执行契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)。本记录不将第一批等同stdin、PTY或全部四项完成。

## 行为与责任

run_command新增可选yield_time_ms：未传保持同步等待，传入后可短观察返回process_id。timeout是独立总执行预算，默认30秒、上限86400秒；yield范围1–30000毫秒。poll_command/stop_command分别续取输出或请求停止并观察，身份绑定Thread/Session，同Session可跨Turn，不是可任意指定的系统PID。

原ManagedWorker继续唯一拥有Execution与Exclusive，早期发布running不释放permit，也不补写第二份原Call Output。续接走Coordination，父/子包装器都转交到底层工具注册表。停止、启动Turn取消、最后宿主丢弃和执行超时均触达owner，回收未确认时不释放占位。Session替换请求停止；应用退出请求shutdown并最多等待5秒，超时写未确认诊断。正常Turn完成允许同Session内继续查询，后续poll取消只结束本次观察。

MXC新增本地take_output增量接口，不改变helper协议、权限或旧Snapshot头部捕获。后端及宿主每流缓冲各64KiB，消费回执每流最多2048字节，UTF-8尾字节保留；byte offset与gap准确表达所观察范围和丢弃。宿主保留最多32个命令身份，不驱逐未读终态；满额拒绝新启动，避免无限堆积。终态仍可排空输出，回执缺失/持久化失败不保证重新交付已消费内容。

共享域Exclusive占用时，已有Skills目录的自动重新发现延至回收后，保留刷新请求。此条件覆盖父/子不同注册表，协调通路仍可达。压缩用的revalidate_manifest只检查已安装目录内存，直接调用，与模型请求投影一致，不再占仓库Worker；显式读取仍走原权限/Worker。

## Codex对照与剩余差距

固定源码`59cd242d5ea7464c8450b9f50a802ffdba0a7407`的unified_exec已有process_id、yield、后续write_stdin与tty路径。CBA本批补齐长运行、短观察、续取增量和停止，但用户选择活动命令保持Exclusive，期间仓库读写仍被拒绝。未实现stdin、PTY、多进程交互终端、跨应用重启恢复或后台任务中心；不复制完整Codex执行栈。

回收结果与supervisor确认worker退出存在短暂窗口，实际Worker准入始终以执行域为准。工具ACK成功不代表进程成功，退出0也不单独证明业务验收。父子协作消息本身不代表组合编码已验收。

## 验证证据

- 工具参数新测试先在旧实现中返回InvalidArguments；短观察与3600秒执行预算现已独立验证。
- MXC增量输出新增5项确定性测试，全crate库19项通过；宿主manager6项通过，覆盖界限、UTF-8、身份归属、取消观察不停止、stop/最后hostdrop/启动取消/总超时，以及观察失败保留可控制身份。
- 库回归290项通过；完整应用测试566项通过、16项既有声明忽略，覆盖模型运行、协作包装器、TUI及国际化。其后共享域和压缩补验单独记录，不将既有全量证据冒充后续改动已重跑。
- `tests/command_skill_continuation.rs`复现压缩在Exclusive期间返回Skills(ExecutionUnavailable)，修正并补全测试所需ThreadStore后2项通过；覆盖非空使用清单的真实持久压缩、普通两Turn、另一独立executor共享域、目录延期刷新及回收后发现新包。最终库290项与MXC库19项也已复验通过。
- 编码工具18项通过、1项原生组合测试未运行；普通run_command两项通过。原生125秒长命令跨Turn续接、首尾输出、活动期仓库拒绝、回收后读取、停止与exit7共三种场景通过（128.76秒）；另两项原生旧同步截断/超时、取消回收通过。
- 首次长命令组合试验中停止用例在首段输出前就请求停止，导致预期文本不存在；改为先观察首段再停止后通过。未把该测试时序问题归为模型或MXC故障。
- 无外部模型请求、无权限配置扩张、无用户文件清理；真实原生测试只使用临时夹具与已安装MXC helper。

最终格式化、git diff --check及本批Markdown相对链接检查通过。按`scripts/dev-install.ps1 -NoPathUpdate`分开构建应用/helper并安装日常debug；安装文件与构建产物SHA-256一致：`ef58cb9086b31825dbfc314e04397386d4b3cfbbc3c31cfc3cf000d3d7b46585`。提交状态由STATUS/Git记载。用户尚未手工体验本批，不以自动化结果代认体验或最终理解复核。
