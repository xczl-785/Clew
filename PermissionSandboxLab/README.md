# PermissionSandboxLab

通过确定性场景学习动作从命令准入、审批、受限执行到失败恢复的完整链路，能区分策略拒绝、审批拒绝、沙箱拒绝和普通命令失败，并判断副作用与重试风险。

这是一个可组合的模拟实验场：配置资源权限、命令规则、审批答复和故障，组合动作并触发运行，通过 trace、有效权限与状态快照观察结果。输入条件由场景提供，过程事件由机制运行产生。

实验契约：[实践任务 0002](../../codex/docs/learning/practice/0002-permission-sandbox-lab.md)。本机源文件为 `D:\Program\codex\docs\learning\practice\0002-permission-sandbox-lab.md`。

## 工作入口

- [协作规则](AGENTS.md)
- [工作区推进流程](../WORKFLOW.md)
- [当前状态与下一动作](docs/STATUS.md)
- [设计准备](docs/DESIGN.md)
- [场景与证据](docs/EXPERIMENTS.md)

## 开始方式

在工程目录运行（无需下载依赖）：

```powershell
cd D:\Program\AgentLab\PermissionSandboxLab
cargo run --offline -- turn-grants
cargo run --offline -- partial-failure
cargo test --offline
```

`turn-grants` 展示同轮批准与复用、下一轮失效；`partial-failure` 展示两个操作成功后越界复制失败。场景中的预期拒绝也是正常实验结果，CLI 成功运行返回 0；未知场景或无效场景配置返回 2。自动验证以 `cargo test` 的断言为准。

输出先列有序 trace，再列每个调用的前后文件快照。`S/T/C` 分别是模拟 Session、Turn、Call；`approval/attempt/sim-process` 是审批、尝试与模拟进程身份，`-` 表示该身份尚不存在。文件快照展示文本，内部和测试保存完整字节。

首版采用固定请求、预设审批答复和内存文件模拟，不需要模型、密钥或网络。FakeExecutor 不提供操作系统安全隔离。

## 组合与观察

场景负责提供条件和动作，不预先编写整条 trace。运行核心不识别“报告案例”等业务场景名，而是按规则处理请求，逐操作检查资源权限并更新内存文件状态。同一组动作可替换权限、审批答复或故障条件进行对照。

无模型阶段，由确定性调用方提出请求；后续是否接模型不影响权限核心独立验证。图形界面和场景文件格式尚未决定，不作为进入实验的前提。

修改 [src/scenarios.rs](src/scenarios.rs) 可组合内置场景；新增自动对照可参考 [tests/scenarios.rs](tests/scenarios.rs)。`Scenario.turns` 的每个内层列表是一轮，列表内多个 `Call` 共享该轮授权。修改规则、申请范围或操作后，再运行观察差异。

核心职责：`model.rs` 定义输入、权限与事件；`runtime.rs` 中 ScenarioRunner 驱动轮次，admit 编排策略与审批，execute/execute_operation 执行受限内存操作；trace 收集器只记录事件。此切片按职责分函数，尚不需要为每层引入 trait 或独立 crate。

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
