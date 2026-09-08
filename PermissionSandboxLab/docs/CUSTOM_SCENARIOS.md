# 自定义场景与测试原理

## 现在究竟是什么

这是一个可以接受新输入的确定性运行器，不是只能播放九个固定案例的脚本。内置场景名称仅由 CLI 选择输入；权限运行核心不根据场景名称、某个固定文件名或测试编号决定结果。

但它也不是任意 shell 的执行平台。命令目前是 `Command { cwd, operations }`，operations 只能组合已实现的 Read、Write、Append、Copy、Network。路径、字节内容、操作顺序及权限可以自定义；增加新操作种类需要修改模型和执行器。

## 哪些内容可以自定义

| 输入 | 可以怎么改 | 边界 |
| --- | --- | --- |
| initial 文件表 | 任意规范虚拟路径与字节内容 | 是模拟文件，不读取同名宿主文件 |
| Command | cwd、五类操作、参数、顺序、组合 | 不接受 `git status` 等 shell 字符串；无进程执行 |
| Profile | 读取/写入目录、network 开关 | 可写隐含可读，正向目录包含，无 deny 子路径/ACL |
| ExecPolicy | 默认 Allow/Prompt/Forbidden，完整命令规则 | 规则按 cwd 与操作列表精确匹配，非 shell token 前缀 |
| Call.requested | 主动申请额外资源、原因 | 不会自动从操作中推导；空申请不证明执行有权限 |
| ApprovalPolicy / reviewer | OnRequest/Never、匹配请求的批准/拒绝及两个时效 | 缺少答复时 ReviewerMissing，不自动批准或弹窗 |
| turns | 一轮多个调用、多轮排列 | 每次 run 新 Session，同步运行 |
| recovery | 原命令、产物期望、恢复申请与故障 | 仅支持返回资源拒绝后有界局部恢复 |
| RuleStore | 内存存储、显式实验文件、预载操作规则 | 文件仅保存规则，不保存运行态资源授权 |
| Fault | 创建失败、操作前故障、部分写入故障 | 是可控注入，不模拟完整 OS/磁盘/网络 |

路径使用 `/custom-input/message` 这样的绝对虚拟路径，不能直接填 `D:\...`，也不允许 `..`、`.`、重复分隔符、反斜杠或 NUL。cwd 用于校验与匹配，操作路径仍须绝对，不自动相对 cwd 解析。

## 可以直接修改并运行的例子

入口：[examples/custom_scenario.rs](../examples/custom_scenario.rs)。在工程目录运行：

```powershell
cargo run --offline --example custom_scenario
```

这个例子不使用内置 scenarios 工厂，自己创建 `/custom-input/message`、`/custom-output/copied` 和 Copy 操作，只替换配置，调用同一个 ScenarioRunner。预期结果在运行后的 assert 中，未传给运行核心。

| 对照 | 只改变什么 | 应观察到的结果 |
| --- | --- | --- |
| 默认允许复制 | 输入可读、输出可写 | Success，目标字节等于源字节 |
| 移除输出写权限 | Profile.write 清空，无显式申请 | SandboxDenied，源保留，目标不存在 |
| 主动申请并批准 | Prompt、requested、ReviewRule | Success，命令/资源各自保存批准 |
| 没有审批答复 | 清空 reviewer | ReviewerMissing，无 Attempt |
| 禁止询问 | ApprovalPolicy = Never | ApprovalDisabled，无 Attempt |
| 命令禁止 | 完整命令规则 Forbidden | PolicyDenied，无审批/Attempt |

修改示例中的路径、bytes、command 或 base.profile，重新运行即可。示例包含断言，改变场景行为后要相应调整断言；断言失败只说明实际结果与写下的预期不一致，不代表运行器只认识原案例。需要完整过程时启用示例中 `report.trace()` 的打印行。

也可在自己的库调用中直接构造：

```rust
let report = ScenarioRunner.run(&my_scenario)?;
println!("{}", report.trace());
```

CLI 目前只识别内置场景名，没有加载任意场景 JSON/TOML 的入口。使用 examples 或集成测试构造 Rust 数据不需要改 CLI；将新场景注册为 CLI 名称才需增加 main 的分支。

## 这些测试如何工作

```text
Arrange：文件、权限、规则、预设审批答复、操作、故障
    ↓
Act：调用真实的 ScenarioRunner / 恢复逻辑 / RuleStore
    ↓
Assert：核对 Outcome、trace 事件顺序、身份、文件字节与审批次数
```

审批答复预设，是替代实验之外的审批人；故障注入，是可重复制造磁盘满等外部条件。两者确实由我们配置，但执行器仍需真正计算准入、有效权限、操作结果和状态变化。例如删掉写权限，不会有人提前把 ResultReturned 写成 SandboxDenied，而是 execute_operation 的资源检查返回该结果。

恢复规则的 ArtifactCheck.expected 是“要求已有文件具有什么内容”，由核验器与文件实际字节比较；它不预设 Matched。bad-artifact 故意改变该期望，实际源文件仍是 complete，不代表写入过程发生过故障。

基础测试证明默认操作与事件、错误和副作用；其余测试检查授权复用、局部恢复及文件存储。多数测试直接断言结构化记录，不依赖文本 trace 的排版。测试报告不是预先录制的 trace 回放。

## 证据能证明到哪里

已验证的是已定义模型和测试组合下的行为；新增自定义示例进一步证明不同路径与配置可以走同一核心。它不等于穷举所有合法输入，不保证没有实现缺陷，更不证明真实 OS 沙箱安全性。

改变已有操作参数与权限不需要修改运行器；新增命令语言、否定资源规则、真实程序或并发模型属于功能扩展。当前是有限操作集上的通用模拟器，不是 Codex 的完整等价实现。详细行为与已知差异分别见 [DESIGN](DESIGN.md)、[Codex 对照](CODEX_AUTHORIZATION.md)。
