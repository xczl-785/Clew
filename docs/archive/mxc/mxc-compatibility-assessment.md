# MXC 适配性评估

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

评估日期：2026-10-28。按[受限执行后端边界](restricted-execution-boundary.md)评估开源后端能否作为有限黑盒承载本项目的受限执行。当前动作由 [STATUS](extraction-status-history.md) 管理。

## 静态结论

MXC 仍适合作为首个后端候选，薄适配边界与现有 Harness 有明确接入点。但不能把“SDK 1.0 稳定”理解成“当前 Windows 的全部隔离、终端与取消能力已经验证”。最终以本轮 GitHub Releases API 核对的最新稳定 `v1.0.1`（2026-10-17）收束，稳定 schema 仍为 1.0.0；此前 v1.0.0 核对发现的关键接口限制已由 subagent 在 v1.0.1 复核。main 文档不替代固定版事实。[发布说明](https://github.com/microsoft/mxc/releases/tag/v1.0.1)

关键接入门槛是：确认选定入口能在启动边界阻止未经接受的宿主 DACL（文件访问控制表）修改回退。现已确认是公开 Rust V1 接口缺口：请求无该字段，转换省略 fallback，底层默认允许 DACL mutation。预先 probe 的结果不是对后续启动的原子保证。该项未解决前，不运行可能落入宿主 ACL 修改路径的探针，不绕到 SDK 隐藏内部接口来假装问题已解决。

证据链：[公开类型](https://github.com/microsoft/mxc/blob/v1.0.1/docs/api-reference/rust/v1/types.md) → [exact 请求转换的 fallback 默认字段](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/src/policy/exact/v1_0.rs) → [底层 FallbackPolicy 默认允许](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/src/core/mxc_common/models.rs)。[稳定策略规范](https://github.com/microsoft/mxc/blob/v1.0.1/docs/containment-policy/1.0.0/policy.md) 明确 `fallback.allowDaclMutation=false` 可拒绝该回退。禁止 DACL 修改不自动等于只允许 PSEC，具体隔离层仍需观察和约束。

## 固定版本能力与适配矩阵

| 项目 | 结论 | 对本工程的影响 |
| --- | --- | --- |
| Rust V1 类型化请求、普通管道执行 | 可复用 | `spawn` 返回执行句柄，适合由 Worker 持有；优先流式消费而非无限量捕获 |
| 路径、工作目录、环境及网络策略 | 有公开表达面，需要适配和实测 | 明确填写批准范围；不把工具/用户目录自动发现结果直接视为授权 |
| 平台与请求能力发现 | 可复用，但只是启动前证据 | `available_backends` 与 Windows request-aware `probe` 可用于诊断；实际启动仍须拒绝不能满足的策略 |
| 程序及参数 | 需要适配 | V1 的 `command` 为字符串，不是 argv 数组；本项目保留程序/参数语义，在适配边界进行平台正确的渲染，验证空格、引号、Unicode及特殊字符 |
| 取消与超时 | 机制可复用，业务语义需本地保留 | `kill`、`kill_for_timeout`、`try_wait`、`wait` 不等于完整 Harness 取消契约；本地记录取消原因和结束是否已确认 |
| 进程输出 | 需要适配 | stdout/stderr 同时排空，限制保留量并标记截断；不能截断后停读导致子进程堵塞 |
| 错误分类 | 部分可直接映射 | 结构化 SDK 错误与命令退出码分开；非零退出不能一概归为权限拒绝，不能自动重跑 |
| Windows ProcessContainer PTY | 本固定版支持列表不包含 | 普通管道命令可继续评估；真正交互式终端若成为必要功能，须重新选择版本/后端，不把 TUI 本身等同 PTY 需求 |
| 严格禁止 DACL 回退 | 已知 Rust V1 接口缺口 | 底层有开关但公开 V1 未暴露；不把 main 的 PSEC 路径或 Codex 的包装行为推广到此 SDK |
| 跨平台 | 有后端路线，未在本工程验证 | Linux/macOS 后续分别评估，不从同一接口推导同等能力 |

公开 API 证据：[V1 operations](https://github.com/microsoft/mxc/blob/v1.0.1/docs/api-reference/rust/v1/api.md)、[V1 types](https://github.com/microsoft/mxc/blob/v1.0.1/docs/api-reference/rust/v1/types.md)、[公开门面与隐藏接口边界](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/src/lib.rs)。

调查中 v1.0.0 的旧分层/系统表与后续文档有差异，v1.0.1 又包含系统文档更新。应以[固定版系统说明](https://github.com/microsoft/mxc/blob/v1.0.1/docs/backends/process-container/os-version-support.md)、实际策略转换和完整请求 probe 共同判断；本机 build 不是实际隔离层的证明。是否需回退取决于完整策略能否由宿主落实，不能只看空请求成功。

底层 [SandboxProcess 合同](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/src/core/mxc_common/sandbox_process.rs) 支持跨线程持有，描述 Windows Job 终止及 wait；也明确后代可能持有输出管道。关闭输出流仅终止读等待，不证明子进程已结束。正常退出后的后代保留、取消清理与父应用异常退出须由选定后端的真实探针确认。

策略辅助函数是策略片段生成器，不是权限批准者。固定版 [policy.rs](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/src/policy.rs) 的工具发现涉及额外目录乃至 PSReadLine 写入路径；适配时应审查并过滤，不能把“让工具能运行”的建议路径全部默认为用户批准范围。

## 本地基线与接入位置

本次静态读取工程源码、契约及既有测试，未执行 Cargo 构建/测试、未增加 MXC 依赖、未安装系统设施或运行真实隔离探针。主 Agent 核对本地接线，subagent 独立核对固定版本 MXC 接口与平台资料；结论在主方整合后使用。

本机查询：Rust/Cargo 1.96.1，Windows DisplayVersion 25H2、build 26200.9711。主工程采用 Rust edition 2024，已有 Tokio 多线程运行时及 process/io-util 等特性。版本信息只是兼容性输入，不是本机隔离能力证明；PATH 与默认 Cargo registry src 的定向检查未发现 MXC 执行器或源码缓存，不代表所有安装位置均已排除。

| 本地事实 | 适配判断 |
| --- | --- |
| `ToolJob` 是接收 `TurnCancellation` 的同步闭包，返回 `ToolResult`；`ToolExecutionRuntime` 使用受监管 std 线程执行 | 有明确容纳同步 SDK 调用的接入位置，无需先把全部工具运行时改成异步。后端句柄应在执行拥有者内部创建并持有 |
| supervisor 在线程实际 join 后释放容量；结果接收方关闭不解除后台执行所有权 | 可以复用监管/容量思路，但适配任务必须在确认底层执行与清理结束后才返回，否则线程退出会提前释放进程容量 |
| Agent 在取消时收集已到结果，未完成调用记为中止且结果未确认，不等待线程退出 | 保留历史真实性，但对会写文件的进程必须增加真实终止接线和结束证据；不得把停止等待当成进程停止 |
| `Coordination` future 随 Agent 丢弃，专门承载非阻塞协调；脱离等待的工作归 Worker | 不因 SDK 提供异步接口就把受限进程塞进可直接丢弃的协调分支 |
| `ToolConcurrency::Exclusive` 可在有遗留 worker 时拒绝冲突操作 | 可作为首轮短进程验证的保守调度候选；它当前只覆盖本执行域，不证明跨进程/跨应用的资源互斥 |
| `ToolResult` 外壳只有内容、错误标记等；32 KiB 截断主要在现有仓库工具序列化路径中完成 | 执行模块内部需保留结构化启动/退出/取消事实，再投影到工具结果；新增进程输出不能假定自动继承仓库工具上限 |

本地证据：[`tools/mod.rs`](../../../src/tools/mod.rs)、[`tools/execution.rs`](../../../src/tools/execution.rs)、[`agent/tool_batch.rs`](../../../src/agent/tool_batch.rs)、[`Cargo.toml`](../../../Cargo.toml)。既有测试 [`tool_execution_lifecycle.rs`](../../../tests/tool_execution_lifecycle.rs) 展示取消后 worker 仍被持有、继续计数，迟到结果不改写历史；本轮仅阅读，未重跑。

### 接入前必须补齐的语义

当前[取消契约](../../contracts/TURN_CONTROL_CONTRACT.md)允许被隔离的遗留只读工作在 Turn 结束后收尾；不能未经讨论把该许可扩大到仍在写文件的进程。后续功能方案须确定有界终止等待、终止未确认期间的冲突准入、应用关闭及迟到完成的呈现；既有 Call 唯一 Output 与不自动重放仍应保留。

批准必须在实际启动前完成，并在启动边界复查取消。现有 `ToolStarted` 表示工具工作被调度，不是受限子进程已成功创建；审批等待、后端准备与实际进程启动不能伪装成同一个事实。

读取/编辑等宿主工具不会因 MXC 子进程受限而自动受限；现行[只读仓库规则](../../../capabilities/bounded-repository-access.md#行为规则)保持不变，未来开放范围由功能方案与契约修改明确。

## 其他 Agent CLI/TUI 的采用证据

2026-10-28 补充调查：主 Agent 检查关联 Codex 源码，subagent 独立调查 Copilot CLI 官方资料。产品采用支持 MXC 方向，但不证明本项目选定的稳定 SDK 入口已经满足约束。

| 项目 | 已确认的做法 | 证据边界与借鉴点 |
| --- | --- | --- |
| Codex CLI/TUI，Windows | 自有 `mxc-sandbox` 适配模块，将自身权限模型转换为 MXC 请求；直接调用固定提交的 `appcontainer_common::BaseContainerRunner`，经当前 Codex 程序的专用入口启动 | 不是公开 Rust V1 的直接消费示例。自有适配层承担策略翻译、能力限制和执行生命周期，依赖更底层组件也意味着升级维护成本 |
| GitHub Copilot CLI | 官方已宣布本地隔离 GA，MXC 负责跨平台系统隔离；CLI 在每次进程启动前解析有效策略，提供 `/sandbox policy [COMMAND]` 预览 | 公开 changelog 提到 `mxc-sdk` 加载；本次未获得内部调用链、固定依赖版本及 kill/wait 算法，不能推定其使用某个 Node API 或原生执行器 |
| Claude Code、Gemini CLI、OpenCode | 本次定向检索未取得足以确认其已集成 MXC 的产品实现证据 | 不能据此断言它们绝对未采用；未来支持公告、第三方包装和共享系统原语不算已发布的原生 MXC 集成 |

Codex 本地快照 HEAD 为 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`；其 Cargo 依赖固定 Microsoft MXC 提交 `6cd3d58f05d3447e67109cfb75e042803b843ca4`，与本报告的 v1.0.1 SDK 入口分开看待。源码证据位于关联仓库 `codex-rs/mxc-sandbox/{README.md,src/lib.rs,src/native.rs}` 与 `codex-rs/Cargo.toml`。该包装只接受其可落实的原生能力，不经通用 dispatcher 进入 ACL 回退。官方 [Windows sandbox 文档](https://learn.chatgpt.com/docs/windows/windows-sandbox) 同时说明：显式选择 MXC 在能力不足时失败，前台命令退出后停止剩余子进程。它不能被理解为无需适配即可获得任意后台服务生命周期。

Copilot 的实际采用见 [GA 公告](https://github.blog/changelog/2026-10-07-local-sandboxing-for-github-copilot-now-generally-available/)。[隔离范围](https://docs.github.com/en/copilot/concepts/security-governance-and-network-settings/about-cloud-and-local-sandboxes)区分宿主 CLI、受限 shell/本地服务和内置文件工具；[有效策略](https://docs.github.com/en/copilot/concepts/security-governance-and-network-settings/understanding-local-sandboxing)在进程启动时确定，现存进程不会因配置修改而自动重新收紧。[CLI changelog](https://github.com/github/copilot-cli/blob/main/changelog.md) 与部分文档的本地网络默认值存在版本漂移，本项目不复制其默认授权范围。

对本项目的补充判断：薄适配层得到实际产品结构支持；本地保留批准、不可变执行策略、取消原因和完成证据。Codex 的固定底层组件方案相较稳定公开入口增加版本耦合；用户后续选择通过独立剥离模块管理这一成本，继续保持有限黑盒边界。其他产品采用不替代本工程的真实隔离和回收验证。

## 构建与交付边界

固定版 [SDK Cargo.toml](https://github.com/microsoft/mxc/blob/v1.0.1/src/mxc-sdk/Cargo.toml) 默认特性为空，Windows 存在 cc/winresource 构建依赖；本机已有 Rust 工具链并不能证明 SDK 构建通过。完整 MXC 仓库的 Node 构建流程不能直接当作 Rust SDK 消费方的必需安装项。WSLC 等可选后端有额外运行资产，当前不为它们扩大验证范围。

未做实际依赖解析和最小编译，因此构建兼容性、运行资产打包、最终程序安装位置下的启动仍为待验证项。后续验证应在独立 scratch 小工程中完成，不能为评估先修改正式 Cargo.toml 或调用会安装主程序的 dev-install 脚本。

## 接入选择与下一项验证

本节的 SDK/执行器比较保留为静态评估依据；随后用户已选择优先剥离 Codex MXC 执行链为独立模块。当前决定见[后端边界](restricted-execution-boundary.md)，执行范围见[独立任务书](codex-mxc-extraction-task.md)。下述两条路线降为备选，原 SDK 缺口事实不变。

结论是“MXC 方向成立；直接使用当前 Rust V1 尚不能表达本轮的禁止宿主 ACL 回退约束”。不以这一缺口否定 MXC 的整个隔离能力，也不把调整该约束默认为用户已经接受。

两条可评估的消费方式：

1. **保留 Rust SDK 路线**：使用确实提供执行时回退控制的受支持版本或上游接口修正后再接入。当前没有验证这样的发布版；不承诺升级到 1.0.1 即可解决，也不先维护 SDK 内部 fork。
2. **官方原生执行器＋稳定 JSON**：v1.0.1 [README](https://github.com/microsoft/mxc/blob/v1.0.1/README.md) 明确提供 `wxc-exec.exe` 等非 SDK 消费入口；稳定策略包含上述开关。它仍可封装在同一薄适配模块内，不是调用完整 Codex。它增加辅助二进制的部署、外层进程取消传播及结果协议核对成本，当前只确认公开入口与字段存在，尚未验证完整行为。

此前建议优先核验第二条入口；该推进建议已被用户选择的 Codex 独立剥离路线取代。若剥离遇到实质成本或能力问题，再使用上述备选比较。

最小验证序列：

- 固定发布资产/源码版本、许可和可信来源，确认运行时明确携带禁止 DACL 回退限制；SDK 路线先解决公开 API 缺口。
- 在独立评估目录完成最小构建或官方执行器检查，先做不创建容器的完整请求 probe，记录 tier、是否需要 DACL augmentation、warnings 和错误。探测成功不替代启动约束。
- 用新建夹具验证允许写、只读/越界拒绝、先成功后失败及子进程同样受限；文件与网络分别取证，不将非零退出猜成资源拒绝。
- 验证持续双路输出、截断、取消、超时、后代持管道及应用退出；检查执行结束与资源回收，不只观察函数返回。

截至本报告，静态评估已收束；真实隔离、网络、进程树终止及编译部署均未验收。下一项工作的核心是消除消费入口限制并取得最小运行证据，尚不需要完整功能清单或通用后端框架。
