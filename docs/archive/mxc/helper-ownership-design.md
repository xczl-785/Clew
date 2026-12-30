# 自有 helper 的 Windows 所有权与父死清理设计

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

2026-10-29 来源修正：本文是早期设计记录，当时漏查了 Codex `windows-sandbox-rs/src/proc_thread_attr.rs` 已有的原子 JOB_LIST/HANDLE_LIST 封装。当前 launcher 已迁移该组件；原子纳管不是必须自写底层的理由。保留此处生命周期分析，完整取舍见[剥离忠实度复核](extraction-fidelity-review.md)，实际来源以 [SOURCES](../../../crates/restricted-execution-mxc/docs/SOURCES.md) 为准。

2026-10-28，只读核查与实施建议；未运行探针、未修改源码或 Clew。范围是普通管道 helper，不设计 PTY 或后台保活。依据 Codex 固定提交 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`；下述三个参考文件工作树无差异。

## 推荐实现

宿主每次执行创建一个匿名外层 Job，唯一长期句柄留在宿主，设置 `KILL_ON_JOB_CLOSE`，不设置 `BREAKAWAY_OK` 或 `SILENT_BREAKAWAY_OK`。helper 创建时即加入该 Job；helper 内创建的 MXC 业务进程与普通后代应继承外层约束，MXC 自身 Job 可嵌套其中。宿主不加入这个按执行创建的 Job。

**严格父死清理建议采用 `STARTUPINFOEXW` 的 `PROC_THREAD_ATTRIBUTE_JOB_LIST` 创建时赋 Job，而不只使用创建后 `AssignProcessToJobObject`。** 后者的 suspended→assign→resume 能防止用户代码抢先运行，但宿主在 CreateProcess 成功与 assign 之间死亡，仍可能留下未纳管的挂起 helper。创建时 Job 赋值关闭这个用户态窗口；真实保证仍须按下述阶段故障夹具验证。Windows 10+ 支持该属性，失败一律拒绝，不能自动退回普通启动或较弱的后赋值路径。[官方属性说明](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)

建议状态流：

```text
Prepared（Job、pipe、属性列表已配置）
  → CreateProcessW(JOB_LIST + HANDLE_LIST + CREATE_SUSPENDED)
  → ContainedSuspended（保存精确 process/thread handles）
  → ResumeThread
  → HelperReady（仅控制协议就绪，尚不代表业务已启动）
  → WorkloadStarted / StartRejected
  → WorkloadExited（业务退出事实）
  → TerminatingRemainingTree
  → Reaped / TerminationUnconfirmed
```

ResumeThread 对刚创建且未被外部干预的初始线程预期返回 1；返回 -1 或其他不符合预期的值，终止 Job 并报告启动失败，不反复恢复或重跑。它取代 Codex 的 `NtResumeProcess`，保留官方 Win32 API 和初始线程句柄即可。[ResumeThread](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-resumethread)

## 可复用与必须改变的上游逻辑

| 固定源位置（相对 Codex 根） | 可借鉴的内容 | 本模块处理 |
| --- | --- | --- |
| `codex-rs/utils/pty/src/win/job.rs:44` | 创建 Job、RAII 关闭与设置扩展限制 | 保留方式，直接只设置 kill-on-close，不默认允许 breakaway |
| 同文件 `:62` | `create_without_breakaway` | 行为目标可复用，但不需要先创建允许 breakaway 再改标志 |
| 同文件 `:197` | 挂起创建，先纳管后恢复；使用创建所得 handle | 保留顺序原则，改创建时 JOB_LIST；保留启动阶段可观测性 |
| 同文件 `:139` | `assign_and_resume_process` 无论 assign 成败都先恢复，再返回 bool | **禁止复用该回退语义** |
| 同文件 `:176–190` | `spawn_background` 纳管失败后重新普通启动 | **禁止迁入该 fallback**，不得业务重跑 |
| 同文件 `:221` | preserve_descendants 会移除 kill-on-close | 首轮不迁入，正常主进程退出也清理剩余后代 |
| 同文件 `:236` | `TerminateJobObject` 显式终止 | 可借鉴，但成功返回只是终止请求成功，仍要结束确认 |
| `codex-rs/utils/pty/src/win/job_tests.rs:11` | 用自有测试二进制分角色、故障 job、无窗口验证 | 可复用夹具结构；上游测试期待 fallback 成功，本模块须反向断言拒绝且无业务标记 |
| `codex-rs/utils/pty/src/child_command.rs:241`、`:338` | prepare_suspended_spawn 与普通 spawn 包装 | 不为几个操作引入整个 pty crate；自有窄 Windows launcher |

若实际复制上述代码，纳入来源哈希、Apache-2.0/NOTICE 与显著修改记录；若依据 API 自行实现，也记录行为参照与差异。JOB_LIST、严格拒绝、取消清理确认和不允许保活是显式派生差异，不能声称逐字等价。

## 句柄继承与协议边界

- Job 使用匿名、不可继承句柄，绝不传给 helper 或业务进程。复制给其他进程会延长最后句柄寿命，破坏父死触发条件。
- 用 HANDLE_LIST 白名单传输 helper 需要的 stdin/stdout/stderr 与独立控制通道端点；`bInheritHandles=TRUE` 只配合该白名单。宿主端点、Job、process/thread handles 均不可继承。创建返回后立即关闭宿主暂持的 child 端点。[CreateProcessW](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)
- helper 启动后在启动 MXC 前清除独立控制句柄的 `HANDLE_FLAG_INHERIT`，检查失败就拒绝业务启动。业务进程只能继承必要标准管道，不能继承 helper 控制写端；否则业务可伪造启动/完成事实，或持有控制通道导致宿主永远等不到 EOF。[SetHandleInformation](https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-sethandleinformation)
- 白名单只限制本次创建；同宿主其他使用全量句柄继承的并发创建仍是需要避免的实现条件。跨进程故意 DuplicateHandle、服务代理创建进程等不是仅靠 Job 的安全边界，不能宣称防御任意宿主权限恶意代码。
- helper 的绝对可执行文件路径用 `lpApplicationName` 明确给出；固定小型启动参数，只传控制句柄等基础信息。业务 argv 通过结构化协议传递，避免在 helper launcher 再实现一套 shell 参数拼接。
- stdout/stderr 与控制通道并行排空；任何流 EOF 都不能单独证明整个 Job 已清空。

## Nested jobs 与失败关闭

Windows 8+ 支持 nested jobs，但有效层次、UI 限制及外层已有策略均可能影响加入成功。Job 层次的成员集合须一致，不能因环境已有 Job 就添加 BREAKAWAY 或改用无约束执行。本模块外层 Job 不加 UI 限制；实际宿主已有 Job 与 MXC 自有 Job 的组合必须实测。[Nested jobs](https://learn.microsoft.com/en-us/windows/win32/procthread/nested-jobs)

创建 Job、配置限制、属性构建、CreateProcess、恢复任一步失败：保持没有可执行的未纳管 helper；已创建的精确 process handle/Job 执行终止和有界确认。错误类型记录具体阶段及 Win32 code，不凭 stderr 判断失败。环境不接受嵌套时报告后端不可用，不修改外层系统设置。

不能采用 `CREATE_BREAKAWAY_FROM_JOB` 绕开本模块 Job。即使下层 MXC 设置自己的 breakaway 标志，也须核对能否脱离我们的外层链；若必须脱离才能启动，就停止该路径。固定 MXC 的具体创建参数见下节；静态核对不能替代实际嵌套兼容测试。

### 固定 MXC 完整源码补充核对

已获取固定提交 `6cd3d58f05d3447e67109cfb75e042803b843ca4`，以下路径相对其 `src/backends/appcontainer/common/src/`：

- `base_container_runner.rs:1498` 创建标志为 SUSPENDED、按管道模式 NO_WINDOW、按环境块 UNICODE_ENVIRONMENT，没有 BREAKAWAY。PSEC 分支 `:1600` 只把 stdin/stdout/stderr 交给 `SecurityEnvironmentStartupInfo`，`:1658` 调用 CreateProcessW。
- `:1816` 创建 `UiJobObject` 后 assign，失败终止刚创建的主进程并拒绝；`:1952` ResumeThread。普通非capture路径仍接受部分历史恢复行为，不能把它当本模块 launcher 的严格恢复断言。
- `job_object.rs:235` 创建匿名、默认不可继承 Job；`:241` 只设置 kill-on-close。`set_ui_limits` 是独立方法（`:269`）；上述 BaseContainer spawn 链没有调用它。外层无 UI limits 的 Job 与该内层结构有静态兼容依据，尚未实测。
- `base_container_runner.rs:2707` 的 try_wait 只反映主进程。`:2734` 的 wait 会请求清理，但普通模式 `:2507–2525` 将 Job drain timeout 只打印 warning 后继续；`:2768` 不等价于树完整清空。Drop `:2780` 同样经此路径。
- 因此模块需要自己的外层 `ActiveProcesses == 0` 证据，不解析依赖 stderr，也不直接把其 wait 成功标成 ResourcesReaped。helper 在其内部创建与 assign 间死亡时，外层 Job 已覆盖普通 CreateProcess 后代，这是外层 owner 的另一项价值。
- legacy `Experimental_CreateProcessInSandbox` 分支仍在 `:1697` 调用环境回退函数；其实际运行行为不可从 PSEC 分支推导。若本轮只接受 PSEC，应明确能力门禁；不得把普通 Job 包装测试当作 legacy/PSEC 两条路径均已验收。

## 结束事实与资源保留

取消、超时、控制协议断连及正常 workload 退出后，宿主都应收敛剩余 helper/后代，不依赖 helper 自愿退出。先保存业务退出事实，再请求 `TerminateJobObject`，这不会把已得到的业务 exit code 改写为清理使用的退出码。[终止 Job](https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-terminatejobobject)

建议在不再允许新外部成员加入的专用 Job 上，有界查询 `JobObjectBasicAccountingInformation.ActiveProcesses` 直到零，同时确认 helper process 已退出、排空 reader 结束。Job completion port 可做唤醒优化，不能仅以缺少/收到通知判定状态；普通 Job handle 等待也不是通用“所有进程退出”信号。[Job 管理](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)、[活动进程计数](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_accounting_information)

超过清理期限则返回/公布 `TerminationUnconfirmed`，执行对象继续拥有 Job 和清理状态，不把执行容量标成可复用。不在此层无限等待调用方，也不静默 detach 后声称回收。Drop 的 kill-on-close 是异常兜底，不等价于本次已观察到的清理确认。

## 最小验证夹具

使用项目自有测试 exe 的 orchestrator、host、helper、descendant 角色；orchestrator 不持有被测 Job 句柄（否则会使父死测试失效）。通过握手取得精确 process handles，而非仅依赖 PID 重查。fixture 文件仅写临时目录；外部 watchdog 在失败时按精确句柄结束测试残留。

| 用例 | 必须观察到的事实 |
| --- | --- |
| 创建阶段故障 | Job/config/attribute/create/resume 各点失败均不出现业务启动标记，无普通 fallback、无重复调用 |
| 恢复前父死 | host 在 CreateProcess 返回、ResumeThread 前挂起等待；外部终止 host 后 helper handle 很快 signaled，未出现业务标记 |
| 运行中父死 | helper 及至少两层普通后代先证明活着；强制终止 host，全部精确 handles 在界限内结束 |
| helper 提前退出 | 后代故意持有 stdout/stderr；宿主仍能终止树、排空管道，不把 helper exit 当树结束 |
| no-breakaway | 后代请求 breakaway；要么创建被拒绝，要么仍受外层 Job 约束，父死后不能存活 |
| 嵌套 Job | host 已在受控外层 Job；helper 再进入本模块 Job、业务进入内层 Job；证明成功受管，或明确拒绝且业务未启动 |
| 控制句柄隔离 | helper 的控制写端不再可继承，受控业务无法写该通道；普通继承的标准流不影响启动事实验证 |
| 取消/超时 | 请求时间、实际结束时间分别记录；反复终止幂等、最终 clean 与 unconfirmed 不混淆 |
| 正常业务退出 | 保留业务 exit 0/1，随后清理剩余后代；helper异常与业务exit 1从独立控制事实区分 |

先验证 launcher 的生命周期夹具，再跑真实 MXC workload；前者证明 Job 包装，不证明 PSEC、文件/网络限制或 MXC 实际继承兼容。测试超时是失败证据，不自动延长或跳过纳管条件。

## 实施所需 Windows API 面

`CreateJobObjectW`、`SetInformationJobObject`、`QueryInformationJobObject`、`TerminateJobObject`；`InitializeProcThreadAttributeList`、`UpdateProcThreadAttribute`、`DeleteProcThreadAttributeList`；`CreateProcessW`、`ResumeThread`、`GetExitCodeProcess`、`WaitForSingleObject`；管道/精确 handle RAII 与 `SetHandleInformation`。`AssignProcessToJobObject` 仅作嵌套验证或对照，不作为严格 helper 启动的唯一纳管步骤。可先实现很窄的 launcher，不引入 PTY、回调注册或另一套通用执行框架。

具体绑定选择 `windows-sys = 0.61.2`，features：`Win32_Foundation`、`Win32_Security`、`Win32_System_JobObjects`、`Win32_System_Threading`、`Win32_System_Pipes`、`Win32_Storage_FileSystem`。它与固定 MXC 的 `windows = 0.62` 是不同 crate，不跨两套绑定直接传 Rust 包装类型；模块边界使用本模块自己的 handle owner。依赖子任务已在 manifest 加入该依赖。

目前 `src/job.rs` 实现 `ExecutionJob`：匿名不可继承 Job、无breakaway、`active_processes`、显式 `terminate(exit_code)`、`wait_empty(Duration)` 返回 `Empty` 或 `Unconfirmed{active_processes}`。OwnedHandle 负责关闭，不提供 preserve API。代码已 rustfmt；本子任务未运行创建进程测试，launcher 及整体编译由主方集成验证。查询异常或超时均不消费 owner，不把未确认当资源回收。
