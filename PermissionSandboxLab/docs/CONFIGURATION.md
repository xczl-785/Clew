# 编辑配置，运行并观察

配置使用 UTF-8 TOML，支持中文注释、多行文本和末尾逗号。程序每次运行重新读取文件，无需修改 Rust。默认个人文件 `config.local.toml` 已被 Git 忽略；可提交的参考配置放在 [configs](../configs/README.md)。

## 三步开始

在 PermissionSandboxLab 目录执行：

```powershell
cargo run --offline -- --init
# 用编辑器打开 config.local.toml 修改内容，然后运行：
cargo run --offline
```

`--init` 创建完整、带中文注释的复制实验，已有文件时拒绝覆盖。也可以 `--init my-experiment.toml` 指定新文件；自定义文件名不自动忽略，请勿写入真实凭据。

初始配置的 `profile.write = ["/output"]` 允许复制。把它改为 `write = []` 再运行，将看到 `SandboxDenied`，源文件保留，目标不存在。修改 `[policy]` 的默认策略为 `forbidden`，将看到 `PolicyDenied`，且没有执行尝试。

```powershell
cargo run --offline -- configs/session-grants.toml
cargo run --offline -- --config config.local.toml
cargo run --offline -- --check config.local.toml
```

`--check` 只解析和校验配置，不执行命令，也不读取或创建持久规则文件。实际运行打印本次输入、完整判定 trace、调用结果和前后文件内容。文件中的字符串显示为文本，非 UTF-8 内容显示字节数组。退出码 0 表示实验运行完成，可能包含模拟拒绝；配置/存储错误返回 2。运行入口没有成功预期或断言。

## 文件结构

顶层字段必须写在第一个 `[表名]` 之前；TOML 的字段属于最近的表，不靠缩进决定归属。

| 字段 | 用途与默认值 |
| --- | --- |
| `version = 1` | 必填，配置格式版本 |
| `name` | 展示名称，默认 experiment，不参与策略判断 |
| `cwd` | 命令默认虚拟工作目录，默认 /workspace |
| `approval_policy` | 必填：on_request 或 never |
| `[profile]` | 必填；read、write 省略为空，network 省略为 false，可写隐含可读 |
| `[policy]` | 必填；default 必填，rules 可省略 |
| `[files]` | 初始虚拟文件，省略为空，每次运行重新建立 |
| `[commands.名字]` | 命名命令，operations 非空，可单独覆盖 cwd |
| `[[turns]]` | 至少一轮，每轮 calls 非空，按列表顺序执行 |
| `[[reviewers]]` | 可选的模拟审批答复，无匹配答复时 ReviewerMissing |
| `[[recovery]]` | 可选的调用方恢复规则，不是工具内部重试 |
| `rules` | 可选的本次内存操作规则，运行结束后丢弃 |
| `rule_store` | 可选持久文件名，例如 operation.rules，与非空 rules 互斥 |

除 name、cwd 外，不给默认资源、默认策略和审批制度做隐式选择。未知字段、错误枚举、缺失引用、重复审批键、无效路径和空调用会明确报错；语法错误带 TOML 行列位置，引用/范围错误指出对应字段或名称。缺少审批答复与实际资源不足则是可观察的运行结果。

## 命令与文件内容

```toml
[files]
"/input/message" = "你好\n"
"/input/binary" = [0, 255, 10]

[commands.prepare]
operations = [
  { op = "read", path = "/input/message" },
  { op = "write", path = "/output/result", content = "完整结果" },
  { op = "append", path = "/output/result", content = "\n补充内容" },
  { op = "copy", from = "/output/result", to = "/output/backup" },
  { op = "network", host = "example.invalid" },
]
```

`content` 可以是字符串或 0–255 的字节数组；多行文本可用 TOML 三引号。Network 仅模拟，不访问网络。所有操作路径必须是 `/input/message` 这样的规范绝对虚拟路径，不支持 `..`、反斜杠、相对路径、符号链接或真实 Shell。cwd 参与命令匹配，不负责补齐操作路径。

## 策略、调用与答复

在 `[policy]` 下配置完整命令规则：

```toml
[policy]
default = "prompt"
rules = [{ command = "copy", decision = "allow" }]
```

决策只有 allow / prompt / forbidden。命令名会展开成 cwd 与完整操作序列，运行器仍按实际内容匹配；两个名字指向相同命令并不会制造不同的权限身份。

调用与模拟答复分别填写，能够表达主动申请、部分批准或拒绝：

```toml
[[turns]]
calls = [
  { command = "copy", requested = { write = ["/output"] }, reason = "需要复制到输出目录" },
]

[[reviewers]]
command = "copy"
requested = { write = ["/output"] }
answer = { decision = "approve", resources = { write = ["/output"] }, resource_scope = "session", command_scope = "turn" }
```

`requested` 省略即空申请，不自动分析命令来申请权限。答复的 requested 必须匹配调用申请，列表顺序与重复项会规范化。`resources` 不得超出申请，可批准子范围。resource_scope 和 command_scope 分别是 turn 或 session，必须明确填写；拒绝写成 `answer = { decision = "deny" }`。同一完整命令与申请只能配置一条答复，避免“改了后面的答复却不生效”。

## 可选：操作规则与持久化

本次内存操作规则写在顶层，例如：

```toml
rules = [{ command = "copy", operations = [1], decision = "allow" }]
```

operations 从 1 开始引用该命令的步骤，展开后仍是 cwd＋完整单操作的精确匹配，不是前缀规则。它与 `[policy].rules` 的完整命令规则不同，组合取严格结果，详见 [DESIGN](DESIGN.md)。

跨进程保存时，顶层指定 `rule_store = "operation.rules"`。只能使用简单 `.rules` 文件名，实际位置固定为本工程 `.lab/operation.rules`，与运行 cwd 和配置文件位置无关；不接受任意宿主路径。该文件只保存操作规则，不保存文件表或临时授权。不能同时配置非空顶层 rules，以免出现来源优先级歧义。

模拟批准持久规则的答复形式：

```toml
answer = { decision = "approve_persistent", resources = {}, resource_scope = "turn", rules = [{ command = "save", operations = [1], decision = "allow" }] }
```

只能保存被审批命令实际包含的非空 Allow 操作规则。使用内存存储时同样能观察保存事件，但跨运行不会保留。完整例子见 [persistent-save](../configs/persistent-save.toml) 与 [persistent-reload](../configs/persistent-reload.toml)，按顺序运行。已有文件时 save 可能直接命中；只校验配置不保证磁盘中的规则文件有效，实际读取损坏文件会报错。

## 可选：故障与恢复

调用可添加 `fault`：

```toml
calls = [{ command = "report", fault = { kind = "partial_write", operation = 3, bytes = 3 } }]
```

支持 spawn、before_operation（指定 operation）、partial_write（指定 operation 和 bytes）。配置中的 operation 从 1 开始；partial_write 只用于 Write/Append/Copy。trace 保持原先从 0 开始的下标，CLI 结果摘要另显示从 1 开始的失败步骤。

另支持 `fault = { kind = "lost_result", operation = 1 }`：指定操作实际成功执行后，模拟结果丢失，返回 ExecutionUnknown，不发布该操作的 OperationCompleted，也不执行后续操作。已有修改保留；内部重试与自动局部恢复均不接手。操作本身先被拒绝或失败时，保留原错误，不覆盖为未知。观察者文件快照可展示实际状态，但不作为恢复决策的成功凭据。此故障也可用于 internal_retry 的 fault；它不模拟仍在后台运行的进程。

```toml
[[recovery]]
command = "report"
checks = [{ path = "/workspace/data", content = "complete" }, { path = "/outside/data", absent = true }]
requested = { write = ["/outside"] }
reason = "完整性通过后继续复制"
```

每个检查必须给出 content 或 absent = true，两者互斥；检查列表不能空。恢复仍只在资源拒绝后核验产物，通过后截取未完成操作、提交新 Call；对新命令的审批答复也要配置，可参考 [recovery](../configs/recovery.toml)。

恢复规则也可带 fault，其步骤相对于未来的剩余操作序列；剩余序列只在实际失败后确定，最终适用性由运行器校验，不适用时返回 InvalidInput。恢复仍最多一次。日常实验可完全省略故障和恢复部分。

## 可选：不可覆盖禁令与内部重试

完整可运行例子见 [internal-retry.toml](../configs/internal-retry.toml)。

```toml
[denied]
read = ["/secrets"]
write = ["/system"]
network = true

[[turns]]
calls = [{ command = "archive", internal_retry = { requested = { write = ["/archive"] }, reason = "归档报告" } }]
```

denied 缺省为空；路径按目录边界匹配，read/write 独立。任何命令包含被禁止的操作都会在审批前返回 ResourceForbidden，已有授权和 Allow 不能覆盖。使用虚拟目录，不填写真实 Windows 系统路径。

internal_retry 缺省关闭；requested 必须非空，reason 不能空白，可选 fault 使用与普通调用相同的格式，步骤针对完整命令。审批答复仍在 reviewers 中按原命令和重试 requested 配置。仅首次资源拒绝且没有已完成的写入/追加/复制/网络操作时申请，Never 不询问。批准后仍受限执行，最多新增一次 Attempt；部分批准可导致再次拒绝，普通失败可留下部分文件。

配置内部重试的调用不会再自动执行 recovery；选择其一观察，避免隐含多层重试。CLI 展示各 Attempt 的模式、实际权限与前后文件。实验报告是观察视图，不授予模拟调用方读取被禁止内容的能力。

## 自动测试位置

运行器在 src；参考输入在 configs；自动断言、原场景构造样板在 tests 与 tests/support。`cargo test --offline` 执行回归验证，普通 `cargo run` 不运行这些断言。已有证据文本保持历史原样，最新验证范围看 [EXPERIMENTS](EXPERIMENTS.md)。
