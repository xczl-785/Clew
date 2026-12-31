# Fixture Repositories

本目录保存 Harness 只读仓库工具的确定性测试输入、标准答案与事件顺序。这里的 “repository” 表示“形状像真实代码库的受控目录”，不是独立产品，也不要求包含 `.git`、构建脚本或可发布配置。

fixture 的价值在于：文件内容、问题、正确答案和证据位置都已知。测试失败时，可以定位到工具、调度、历史或证据拼装，而不必猜测真实模型为何改变回答。

## 使用边界

- 测试把 `rust-sample/` 或 `cpp-sample/` 本身绑定为 `RepositoryRoot`。
- Harness 只能通过公开的只读工具观察内容；测试代码不能把答案偷偷注入模型请求。
- 行号为 1-based，路径使用相对于对应 fixture 根目录的 `/` 形式。
- fixture 保持微型、稳定和带有刻意干扰，不追求表达完整语言生态。
- 样本用于静态读取，不要求编译。

## Skills recovery sample

`recovery-sample/recovery.rs` 是 Skills 实践的微型恢复问题，按只读文本读取，不编译。问题：请求执行后崩溃，重开能否判断远端结果、是否自动重放？标准事实：`dispatch` 先同步 Requested、执行远端、再同步 Acknowledged；执行后确认前崩溃时，只有 Requested 不能证明远端结果。`reopen` 将无终结记录的请求标为 OutcomeUnknown，不调用 Remote，不自动重放；下一次 reopen 不重复返回已标记的不确定项。接口本身不证明底层存储的真实断电持久性。

对应方法包在 `tests/fixtures/skills/recovery-analysis/`，仅说明分析步骤，不包含此样本答案。`skills_live_check::live_skills_recovery_comparison` 是显式启动的真实模型对照，默认测试忽略；两组均读取相同仓库，仅第二组加载方法。一次成功回答不证明方法稳定提升分析质量。

## Rust sample

### 文件树

```text
rust-sample/
├─ Cargo.toml
└─ src/
   ├─ main.rs
   ├─ app.rs
   ├─ config.rs
   └─ diagnostics.rs
```

### R1：入口与直接调用

问题：`这个程序的可执行入口在哪里，它直接调用哪个函数？`

完整仓库标准答案：`Cargo.toml:8` 把 `src/main.rs` 声明为二进制目标；入口是 `src/main.rs:5` 的 `main`，它在 `src/main.rs:7` 直接调用 `app::run()`。

首个正常闭环只要求证明其中的最小答案：入口是 `src/main.rs:5` 的 `main`，它在 `src/main.rs:7` 直接调用 `app::run()`。除非当前 Turn 另行读取 `Cargo.toml`，最终回答不得声称已经验证二进制目标声明。

这个问题用于第一个 `search → read → answer` 正常闭环，不要求继续证明 `app::run` 内部行为。

### R2：跨模块调用与同名干扰

问题：`从程序入口到配置名称的读取路径是什么？哪个同名 run 不是这条路径的一部分？`

标准答案：调用路径是 `src/main.rs:7` 的 `app::run()` → `src/app.rs:3` 的 `crate::config::load()` → `src/config.rs:1` 的实现；被读取的配置名称是 `src/config.rs:2` 的 `fixture-config`。`src/diagnostics.rs:1` 也定义了 `run`，但没有模块调用指向它，因此它是干扰符号。

这个问题验证 Agent 不能把文本搜索命中的所有同名函数都当成真实调用路径。

## C++ sample

### 文件树

```text
cpp-sample/
├─ main.cpp
├─ application.h
├─ application.cpp
├─ configloader.h
├─ configloader.cpp
├─ featureflag.h
└─ unusedrunner.cpp
```

### C1：声明、定义与入口调用

问题：`main 调用的 Application::Run 在哪里声明、在哪里定义，它接着调用什么？`

标准答案：`main.cpp:6` 调用 `Application::Run`；它在 `application.h:6` 声明，在 `application.cpp:4` 定义，并于 `application.cpp:6` 调用 `LoadConfig()`。`LoadConfig` 的定义位于 `configloader.cpp:3`。

`unusedrunner.cpp:1` 的自由函数 `Run` 只是同名干扰，不能替代成员函数定义。

### C2：证据不足

问题：`IsExperimentalEnabled 的返回值是怎样计算出来的？`

标准答案：仓库只能证明 `featureflag.h:3` 存在声明，没有实现或调用证据；因此无法从当前仓库确定其返回值如何计算，必须明确回答证据不足。

这个场景验证 Agent 不会根据函数名或常识编造实现。

## 第一个正常闭环剧本

固定输入：

```text
RepositoryRoot = rust-sample/
Question = 这个程序的可执行入口在哪里，它直接调用哪个函数？
```

这个测试使用真实的 `search_text` 和 `read_file` Handler 读取 fixture。`tests/support/` 中的确定性 Model 替身只固定每一步返回的 Call 或最终回答，测试不得向模型请求预先注入工具 Output 或标准答案。R1 的完整仓库答案另由 `Cargo.toml:6-8` 固定，但该事实不属于当前三步闭环获得的证据；后续完整代码库问答场景再要求 Agent 主动获取 manifest 证据。

预期事件序列：

| 顺序 | 当前 Step 的模型可见事实 | 模型产出 | Harness 必须完成的动作 |
| --- | --- | --- | --- |
| 1 | 用户问题、四项 ToolSpec、Repository Binding 摘要 | `FunctionCall(call_id=c1, search_text, query="fn main")` | 先记录 c1，再执行搜索并记录对应 Output |
| 2 | 原历史、c1 及其 Output | `FunctionCall(call_id=c2, read_file, path="src/main.rs", start_line=1, end_line=8)` | 先记录 c2，再读取并记录对应 Output |
| 3 | 原历史、c1/c2 及两个 Output | 最终回答，无 FunctionCall | 记录回答并完成 Turn，不执行额外工具 |

c1 的预期 Output 语义：

```text
query = fn main
matches = [
  { path = "src/main.rs", line = 5, text = "fn main() {" }
]
truncated = false
```

c2 的预期 Output 语义：

```text
path = src/main.rs
start_line = 1
end_line = 8
lines = [
  "1: mod app;",
  "2: mod config;",
  "3: mod diagnostics;",
  "4: ",
  "5: fn main() {",
  "6:     // The fixture keeps the executable path deliberately small.",
  "7:     app::run();",
  "8: }"
]
truncated = false
```

以上固定模型可观察到的语义；具体类型与序列化以实现为准，示例不另行定义传输schema。

最低断言：

1. 一个用户问题只创建一个 Turn，但产生三个 Step。
2. c1、c2 都先于各自 Output 出现在 History 中。
3. 每个 Output 的 `call_id` 与原 Call 相同。
4. Step 2 能看到 c1 和 Output；Step 3 能看到 c1、c2 及两个 Output。
5. 最终答案使用语义断言而非整段字符串匹配：必须说明入口是 `main`、直接调用是 `app::run()`，并分别包含 `src/main.rs:5` 和 `src/main.rs:7`。
6. 最终答案不引用仓库绝对路径，不声称已经验证 `Cargo.toml` 或证明 `app::run` 的内部行为。
7. 最终回答出现后 Turn 结束，确定性 Model 替身不再被采样，也不执行第三次工具调用。

具体内部类型名可以调整，但这些可观察顺序不能由实现自行改变。

## 独立 coding eval

[`eval-coding/`](eval-coding/) 保存可信的依赖零下载 Rust 验证器；固定输入、任务与离线 Call 脚本在 `src/eval_harness/cases.rs` 编译时嵌入。定位题复用 `rust-sample/`，每题都在临时副本运行。独立入口与评分边界见[轻量编码效果回归](../../../docs/guides/coding-eval.md)。该入口不会被日常测试自动触发真实模型调用。
