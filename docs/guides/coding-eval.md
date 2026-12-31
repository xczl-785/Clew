# 轻量编码效果回归

`clew eval` 是显式运行的固定任务集，不属于日常 `cargo test` 的模型测试。默认 **dry-run，不读个人模型配置、不需要凭据、不调用供应商**。真实模式必须同时指定 `--live --profile NAME`，会产生该 profile 的正常模型费用。

## 运行

```sh
# 列出任务；开发树可把 clew 换成 cargo run --locked --bin clew --
clew eval --list
clew eval --output /path/to/eval-baseline
clew eval --output /path/to/eval-current --baseline /path/to/eval-baseline/report.json

# 按需真实模型，沿用本机已有配置/profile、凭据和网络传输
clew eval --live --profile my-profile --output /path/to/live-run
clew eval --live --profile my-profile --case cross-file --output /path/to/one-case

# 显式离线框架回归（含错误答案/预算失败/继续执行和 diff）
cargo test --locked --bin clew eval_harness::tests -- --include-ignored --nocapture --test-threads=1

# 用合成本机SSE服务走真实 --live 入口，仍不需要key、不产生供应商费用
python3 scripts/check-coding-eval-live.py --binary /path/to/clew --output /path/to/live-fixture
```

`--case` 可重复，未知 ID 报错而不是悄悄跑空集合。省略 `--output` 时在系统临时目录生成唯一结果目录并打印位置。每题使用该目录下的独立临时副本及独立的 thread/session identity（同题内保持一致，跨题或重跑不共用供应商会话身份与缓存亲和键），已完成的题目立即写入 `report.json` / `report.md`；正常结束后删除副本，报告保留。不会改动 fixture 原件或日常会话；不要把报告输出指定到有同名重要文件的目录。未确认命令回收时保留该题副本并在控制台给出位置，不冒称清理完毕。

可执行验证器需要 `rustc` 在 PATH 中，无需下载 crate。macOS 使用既有 Seatbelt 后端；Windows 使用既有 MXC helper，因此 Windows 宜通过打包入口得到含 helper 的开发构建，而不是假定裸 Cargo binary 自带 helper。其他平台未提供受限命令后端时，代码定位仍可执行，需命令验证的题目如实失败，不退回普通 shell。

### Windows 原生离线回归

裸 Cargo 测试程序不会自动带上打包目录的 helper。先单独构建已有 MXC helper，再为**测试进程**指定绝对路径（PowerShell，在仓库根目录运行；需要既有 Windows Rust/MSVC 构建环境）：

```powershell
$nativeTarget = ((rustc -vV | Select-String '^host: ').ToString() -replace '^host: ', '').Trim()
cargo build --locked --package restricted-execution-mxc --no-default-features --features helper-backend --bin mxc-helper --release --target $nativeTarget --target-dir target/eval-mxc
if ($LASTEXITCODE -ne 0) { throw 'MXC helper build failed' }
$env:MXC_TEST_HELPER = (Resolve-Path "target/eval-mxc/$nativeTarget/release/mxc-helper.exe").Path
cargo test --release --locked --bin clew eval_harness::tests -- --include-ignored --nocapture --test-threads=1
```

helper 的构建与 Clew 测试分开调用/缓存，避免将 `helper-backend` feature 合并到宿主构建。也可将 `MXC_TEST_HELPER` 指向同版本已打包开发构建里的 `mxc/0.1.0/mxc-helper.exe`。该覆盖只在 Windows 的测试构建中启用；正常 `clew eval` 仍仅从安装布局读取 helper，不读取此变量、不搜 PATH、不降级普通 shell。没有设置变量时测试仍使用安装布局。

若真实命令启动返回 `RestrictedExecutionHelperUnavailable`，Eval 会在控制台说明受限命令 helper 不可用，并在没有更早失败原因的报告中记录 `command_helper_unavailable`，不再把它误写成普通 `verification_failed`。普通非零退出、权限拒绝和其他启动错误不会被归入此类别；只读定位题也不会仅因缺 helper 被预先阻断。此分类来自宿主错误码，不保存命令输出或机器路径。

## 固定题目与评分

| ID | 工作 | 确定性验证 |
|---|---|---|
| `locate-entry` | 复用 Rust sample，找入口与直接调用 | `main` / `app::run` 及两个固定行号证据；不改原文件，不使用写入/命令工具 |
| `single-file` | 修正金额折扣下溢 | 独立边界组合测试，保留公开签名及无关原件 |
| `cross-file` | Money 字段与 ledger API 从 i32 迁至 i64 | 类型检查、超过 i32 范围的求和与空集合测试 |
| `command-debug` | 先复现计数测试失败，再修正并重跑 | 固定测试输出的版本标记与真实完成退出绑定，失败→成功；固定测试不变；可信验证器复验 |

测试输入与评分标准固定，不把标准答案或模型的预先生成工具结果注入请求。dry-run 仅用桩模型返回 Call/回答，仍由真实 Agent 组装默认提示词、执行 ToolRegistry、编辑副本、运行受限命令并评分。桩模型成功不证明真实模型会选择正确行动。

真实模式复用 `ModelSnapshot`、`ProductionModel`、核心 `Agent`、默认 coding/compaction 提示词、`ModelCompactor`、profile 上下文预算/请求期限与现行重试策略。Eval 不复制 HTTP loop。工具仅使用固定副本、原仓库读取/编辑/命令协议；不加载个人 MCP、网络检索、全局规则、额外可写根或个人 Skills。fixture 根内的项目规则按正常文件名发现；发现根固定在该副本，避免输出目录位于某个 checkout 时意外继承其上级规则。此范围用于比较模型/提示词/压缩的变化，不代表完整桌面、持久恢复、多 Agent、个人插件配置的评测。

## 指标与 diff

每题记录通过与失败类别、验证项、模型 Step 数、实际采样次数（含重试/压缩）、工具调用数与成功率、耗时、已接受的供应商 input/output/cache-read/cache-write token 与缓存命中率。成功率分母为已接受 Call 数；未返回 Output、工具错误、非零命令退出不算成功。因此 `command-debug` 正确复现原错误时，题目通过但工具成功率低于 100% 是正常现象。

耗时为解题回合（模型等待与解题工具执行），不含独立评分器及收尾；验证器及收尾工具不混入解题指标。无供应商用量或未报告缓存值显示 `null` / `n/a`，不伪装为零；dry-run 无真实用量。缓存命中率沿用 [MS-019](../../capabilities/model-services.md#ms-019-模型用量与缓存命中观测) 的共享计费输入公式：全部已测量样本都报告 cache-read 时，`sum(cache-read)/billed_input_tokens`；缺失 cache-write 按0参与比例、写入计数仍为 `null`，已知写入照实计算。零输入不计算；任一已测量样本或聚合缓存读写超过供应商输入时比率为 `null` / `n/a`，不可用其他正常样本抵消异常。单题异常以可选 `cache_usage_anomaly: true` 记录，旧报告没有该字段仍可读；原始计数与题目得分不变。若旧基线曾含不一致的缓存计数，重新采样后再比较命中率，避免把旧计算问题当模型回归。用量仅是已接受响应的观测值，不是完整供应商账单。

JSON baseline 按 case ID 对齐，输出 pass→fail、步数/工具数/耗时/token/缓存率差异，以及新增和未运行题目。不同 suite/schema 拒绝对比；不同运行模式/平台明确标注，不把 dry-run 与真实模型或异机耗时视为同口径结果。耗时本身不是确定值。Markdown 同时包含逐题结果和 diff。

## 预算、限制和残余风险

- 每题默认 1800 秒、200 次模型采样（包括摘要/重试），分别用 `--timeout-secs` / `--max-samples` 覆盖。这只是显式 Eval 预算，不改变日常 Agent 无固定调用次数上限的契约。
- 可信验证器和离线脚本命令默认 120 秒，`--command-timeout-secs` 可改，沿既有命令范围 1–86400 秒；真实模型自己指定的命令仍遵循原工具契约，整个题目受总预算控制。
- 超时请求协作式取消并等本轮收口，不直接丢弃在途 Worker。对已返回 process_id 的命令使用同 Session 的 `stop_command` 收尾，之后等待监督域回收最多 30 秒；未确认则报告失败并保留副本。沿用现有平台进程组/Job 回收边界，无法保证回收主动脱组后代或宿主硬退出。
- 使用既有 workspace-write（含系统临时根可写，保持编译器正常临时文件行为）、网络 deny 与 Ask 准入，不自动扩权、不使用个人额外可写根。沿生产 broker 的 32 个待审容量；固定题不需要授权扩展。非交互 Eval 对需要人审的操作返回拒绝，不等待无人处理的弹窗，普通获准工作区操作不受影响。原命令沙箱仍允许其契约内的广泛读取，不宣称是隔绝整个宿主读取的恶意代码沙箱；只评估可信自有微型任务，不加载不可信大型 benchmark。
- 单题失败不停止后续题目；配置、参数、报告写入不可用等批级错误返回 2。运行完成且全通过返回 0，任一题失败返回 1。报告写入失败时不会继续花费后续模型费用。
- 评分是固定小题的防退化信号，不是通用能力排名。定位题接受预定证据字符串；代码题由独立可信检查编译执行，允许等价实现，但不验证任意需求或评分器对抗。变更 fixture/rubric 时更新 suite ID，旧基线不可直接比较。
- 报告不保存回答、工具正文、供应商原始错误、密钥或机器绝对路径；绝对输出/保留副本路径仅在本机控制台显示。真实模式凭据/API、真实自主修复质量及 Windows 原生运行需另行实测，不由离线通过代替。


## 已验证与未验证

2026-12-31，macOS arm64 release：11 项定向回归通过；正常 CLI 在隔离 HOME、故意无效的个人配置和移除 API-key 环境变量后，两次全量均 4/4，通过率 100%。每轮 15 个模型 Step、11 个解题工具调用，其中 10 个成功；另一个是 `command-debug` 要求先复现的失败，随后修复成功。四题预算失败仍完成整批记录，单题过滤正常，17 个源 fixture 文件前后 SHA-256 一致，输出报告不含机器路径。跨题及重跑的会话身份隔离、同题请求身份稳定、超时、后台命令收尾、请求扩权被拒、错误答案及仅引用但未读取证据的负例均有回归。命令排错题拒绝“无关命令失败→正确补丁→无关命令成功”，接受 quiet/改名检查程序，并验证 yield/poll/完成通知的结果归因。

`check-coding-eval-live.py` 通过隔离 fake profile、无凭据的本机合成 SSE 服务验证真实 `--live` 接线：3 个 ProductionModel 请求、两次真实仓库工具调用，合成 input/output 为 300/30，cache-read 150（50%），配置字节未变。这只是模拟传输经 live 入口，不是供应商性能/计费/自主解题证据。未调用任何真实付费模型；Windows 原生 helper、真实供应商授权及模型自主修复质量仍未验证。
