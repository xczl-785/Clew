# PermissionSandboxLab

通过确定性场景学习动作从命令准入、审批、受限执行到失败恢复的完整链路，能区分策略拒绝、审批拒绝、沙箱拒绝和普通命令失败，并判断副作用与重试风险。

这是一个可组合的模拟实验场：配置资源权限、命令规则、审批答复和故障，组合动作并触发运行，通过 trace、有效权限与状态快照观察结果。输入条件由场景提供，过程事件由机制运行产生。

实验契约：[实践任务 0002](../../codex/docs/learning/practice/0002-permission-sandbox-lab.md)。本机源文件为 `D:\Program\codex\docs\learning\practice\0002-permission-sandbox-lab.md`。

## 工作入口

- [协作规则](AGENTS.md)
- [工作区推进流程](../WORKFLOW.md)
- [当前状态与下一动作](docs/STATUS.md)
- [设计准备](docs/DESIGN.md)
- [Codex 授权复用源码与测试对照](docs/CODEX_AUTHORIZATION.md)
- [Codex 持久规则与组合命令对照](docs/CODEX_PERSISTENT_RULES.md)
- [场景与证据](docs/EXPERIMENTS.md)

## 开始方式

在工程目录运行（无需下载依赖）：

```powershell
cd D:\Program\AgentLab\PermissionSandboxLab
cargo run --offline -- turn-grants
cargo run --offline -- session-grants
cargo run --offline -- command-session
cargo run --offline -- persistent-save
cargo run --offline -- persistent-reload
cargo run --offline -- partial-failure
cargo run --offline -- recovery
cargo run --offline -- recovery-bad-artifact
cargo run --offline -- recovery-disk-full
cargo test --offline
```

`turn-grants` 展示同轮批准与复用、下一轮失效；`partial-failure` 展示两个操作成功后越界复制失败。场景中的预期拒绝也是正常实验结果，CLI 成功运行返回 0；未知场景或无效场景配置返回 2。自动验证以 `cargo test` 的断言为准。

三个恢复对照使用同一调用方恢复机制：`recovery` 校验源内容后申请权限，仅继续未完成操作；`recovery-bad-artifact` 因文件内容不符合预期而停止；`recovery-disk-full` 已有权限但目标只写入部分字节，归类为普通执行失败，不再申请权限。

输出先列有序 trace，再列每个调用的前后文件快照。`S/T/C` 分别是模拟 Session、Turn、Call；`approval/attempt/sim-process` 是审批、尝试与模拟进程身份，`-` 表示该身份尚不存在。文件快照展示文本，内部和测试保存完整字节。

`recovery-of` 指向引发新请求的原 Call；`failed operation` 是该调用内部从 0 开始的操作下标。ArtifactChecked 和 RecoverySubmitted 在原 ResultReturned 之后发生：这是调用方检查结果并提出新请求，不是旧进程原地续跑。

首版采用固定请求、预设审批答复和内存文件模拟，不需要模型、密钥或网络。FakeExecutor 不提供操作系统安全隔离。

## 组合与观察

持久规则演示分两个进程运行：`persistent-save` 首次审批后将操作 A 的规则写入本工程 `.lab/operation.rules`；`persistent-reload` 新建 Session 并重载规则，先执行 A，再提交 A+B。A 命中 Allow，新增 B 未匹配，默认 Prompt，预设审批拒绝，因此组合请求没有 Attempt。已有规则文件时再次运行 save 会直接复用；首次保存的 trace 见 docs/evidence/persistent-save.txt。

规则文件只保存 cwd、完整单个 Operation 与 Allow/Prompt/Forbidden 决策，不保存资源授权或命令缓存。这里是单操作精确匹配（包括写入内容），不是 Codex 的参数前缀语法。`.lab` 已忽略，绝不读取或写入真实 Codex 配置；只有显式规则存储使用宿主文件 I/O，命令读写仍在内存中模拟。普通 `run` 使用临时内存规则存储，跨 run 保留需显式传入同一存储或文件路径。

`cargo test --offline --test persistent` 验证新 Session 的规则重载、资源不继承、组合决策、保存失败与损坏文件。FileRuleStore 用版本头和十六进制字段保存规则，临时文件写完后替换目标；本实验按单写入者运行，不提供多进程并发更新锁。

`command-session` 展示命令批准的跨轮复用：T1 批准命令与资源为 Session；T2 的 C2 同键命中，C3 改变显式申请后重新审批，并按预设答复拒绝。`CommandAuthorizationChecked.source` 为 Policy/Turn/Session/Missing，`CommandApprovalStored` 记录保存范围。

新答复 `Approve { resources, resource_scope, command_scope }` 分别选择资源与命令批准的 Turn/Session 时效。命令缓存键为完整 Command（cwd 和操作）加排序去重后的显式 requested Profile；原因、CallId、故障注入不参与匹配。两级命令缓存使用同一键。缓存命中只解决命令批准，资源仍单独检查。旧 ApproveTurn 与 ApproveSessionResources 保留其原有时效含义。

`session-grants` 展示 T1 批准 `/data` 的 Session 资源权限，T2 换命令写 `/data/b` 成功、写 `/other/c` 被拒绝。`ApproveSessionResources` 只延长资源授权，Prompt 命令批准仍限本 Turn。`ResourceAuthority` 分别展示默认、Session、Turn 三份资源权限；SessionStarted/Ended 的 T0 表示事件属于 Session，没有所属 Turn。

每次 `ScenarioRunner.run` 是新的运行态 Session，授权不继承；可用上一份报告的 final_files 初始化新场景来保留文件。运行 `cargo test --offline --test session` 验证新 Session 无旧权限、混合授权分别失效、命令独立准入及恢复调用复用资源。每份报告的 S1 是局部编号，不表示多个 run 共用同一个 Session。实验未实现持久 Thread 或恢复对话。

场景负责提供条件和动作，不预先编写整条 trace。运行核心不识别“报告案例”等业务场景名，而是按规则处理请求，逐操作检查资源权限并更新内存文件状态。同一组动作可替换权限、审批答复或故障条件进行对照。

无模型阶段，由确定性调用方提出请求；后续是否接模型不影响权限核心独立验证。图形界面和场景文件格式尚未决定，不作为进入实验的前提。

修改 [src/scenarios.rs](src/scenarios.rs) 可组合内置场景；新增自动对照可参考 [tests/scenarios.rs](tests/scenarios.rs)。`Scenario.turns` 的每个内层列表是一轮，列表内多个 `Call` 共享该轮授权。修改规则、申请范围或操作后，再运行观察差异。

核心职责：`model.rs` 定义输入、权限与事件；`runtime.rs` 中 ScenarioRunner 驱动轮次，admit 编排策略与审批，execute/execute_operation 执行受限内存操作；trace 收集器只记录事件。此切片按职责分函数，尚不需要为每层引入 trait 或独立 crate。

恢复条件放在 `Scenario.recovery`：按原命令匹配 RecoveryRule，指定产物期望、申请范围和原因。[src/recovery.rs](src/recovery.rs) 根据错误类型、失败位置、可读性和字节比较提出后续 Call。`expected: Some(bytes)` 校验完整内容，`None` 要求路径不存在；两者都先检查调用方的读取权限。没有恢复规则的场景行为保持不变。

当前只支持资源拒绝后的局部继续，每个显式调用最多生成一个恢复调用，且必须经过完整准入；拒绝、内容不符、无法核验、普通故障或恢复再次失败均停止该恢复分支。场景中其他显式安排的调用仍按原顺序执行。真实 shell 没有本实验这样的结构化操作下标，不能直接套用这个“截取未执行操作”的算法。

虚拟路径统一使用区分大小写的绝对 `/path`，拒绝 `..`、`.`、重复分隔符和 Windows 路径；无符号链接及操作系统 ACL。可写范围在本实验中同时可读。命令就是强类型操作序列，不接收真实 shell 字符串。Network 操作只产生模拟输出。

## 部分副作用与恢复验收案例

追加日志 → 生成报告 → 越界复制失败 → 检查报告内容或哈希 → 取得明确资源范围的 Turn 授权 → 仅重试复制。

验收时应解释报告为何保留、日志为何只追加一次，以及本轮获批范围为何可以轮内复用，却不能扩大到其他资源或延续到下一轮。

此案例用于覆盖部分副作用和恢复契约，不决定实验场的通用接口或全部推进顺序。

## 推进顺序

1. M0：学习者解释类型、行为、不变量和场景预期，再形成设计。
2. M1：实现 Turn 范围批准、逐操作权限检查、部分副作用与模拟故障。
3. M2：核验产物后提出新请求，仅重试必要操作；再实现 Session 与 PersistentRule。
4. M3：Fake 验收后复用现成沙箱做真实观察，分别保存证据并完成学习者复述。
