# 2026-10-28 验证记录

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../README.md)，当前工作只看[CBA STATUS](../../../docs/STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

本记录区分每次实际证据；不将静态能力声明当作真实隔离验收。Windows x64，Rust 1.96.1 MSVC；固定 MXC rev 与依赖清单见 SOURCES/THIRD_PARTY_NOTICES。

## P1 构建与 P2 最小闭环

- 使用独立 Cargo.toml/workspace/lock，本工程 `local/cargo-home` 获取固定 MXC 及依赖；无 Codex path 依赖。首次网络获取受工具环境限制，固定 Git 源获取采用进程级配置，registry 获取经工具授权在宿主执行，未修改全局配置。
- `cargo check --all-targets` 通过；独立普通测试最初5项协议测试通过，后续增加策略与部分启动失败测试后11项通过。
- 协议核心三项先观察预期失败，再实现通过；后续帧与映射测试覆盖版本、保留字段、截断、非法顺序以及启动事实与退出事实分离。
- 工具沙箱内原生探针实际失败：`NotStarted(BackendUnavailable)`，资源已回收。独立 `mxc-capabilities` 显示 API可加载、deny-path为true、PSEC create/close为false。
- 同一无业务负载能力探针在经工具授权的宿主环境执行，PSEC create/close为true。随后宿主运行真实MXC自有fixture成功；未更改系统配置、安装设施、启用ACL回退或改用普通执行。

## 已执行的行为矩阵

宿主命令：设置本工程 CARGO_HOME 后，`cargo test --locked --offline --test execution --test parent_death -- --ignored --nocapture --test-threads=1`。

| 测试 | 本次结果与边界 |
| --- | --- |
| atomic_job_contains_mock_helper_and_descendant | 通过；自有mock helper与持管道后代都被外层Job收回。只证明外层纳管，不证明MXC限制 |
| native_arguments_and_business_exit | 通过；空参数、空格、引号、Unicode精确数组回显与显式环境哨兵正确，业务exit0/exit1可区分 |
| native_file_restrictions_preserve_prior_side_effects | 通过；只读子目录可读但写失败，deny子目录读写均PermissionDenied；后代写也失败；允许写先完成的副作用保留，既有禁止目标内容不变。只操作local/test-fixtures |
| native_loopback_network_modes | 通过；受控127.0.0.1服务，Allow/HostLoopback连接成功、Deny失败；不扩大为公网、DNS或全部接口方向已测 |
| native_output_cancel_timeout_and_descendant_cleanup | 通过；双路各256KiB输出保留1234字节并标截断；根退出后后代收尾；运行中取消/超时后确认回收，观察预算不足仍保留started事实 |
| killing_host_reaps_helper_and_descendant_without_cooperative_cleanup | 通过；终止host前保留helper/后代精确句柄，硬退出host后均结束。为外层Job父死证据，不是原生MXC策略测试 |

本次汇总为11项普通测试及6项显式进程测试通过。数量不是覆盖结论；新增后续修改须补相应验证。

## 集中轻量复核修正

spawn失败不能一概称未启动：固定MXC在创建后仍可返回启动错误，现映射为LaunchFailedUnconfirmed，并由外层Job回收。Snapshot现保留实时事实，终态队列统一处理，避免helper退出与控制事件竞争造成错报。业务Exited不等于资源回收，后者要求外层Job为空且全部pipe worker结束。

## 尚未验收

路径别名/硬链接、授权范围外兄弟目录、IPv6与非loopback受控网络、创建后恢复前父死故障注入、真实MXC父宿主硬退出以及独立staging运行需补充。glob/符号路径/卷根授权及隐式平台授权当前明确不支持；不是完整Codex策略语言迁移。当前还没有CodebaseAgent接入。

## 后续边界失败与交付检查（覆盖上节对应状态）

- 新增 `native_outside_grant_and_denied_hardlink`：第一段越界兄弟目录写入被拒绝、原文件内容保留；第二段预建硬链接在允许目录中，原文件列入deny后仍通过别名读到 `original`，实际RootExited(0)，预期RootExited(18)/PermissionDenied，测试失败。资源确认回收。停止扩大真实验证，未修改断言使其通过。
- IPv6扩展测试已编写编译，但因前一个门槛失败，条件命令没有执行它，不能沿用先前IPv4结果称IPv6通过。非loopback、DNS和代理端口隔离均未验收。
- 静态链路分析见[硬链接调查](hardlink-investigation.md)，不能仅凭这一次结果断言所有版本/策略或内核实现缺陷。
- 修正非法控制事件的停止原因投影，fixture保留故意不等待后代的场景并明确clippy例外；`cargo clippy --locked --offline --all-targets -- -D warnings`、fmt及11项普通测试通过。普通测试有7项显式进程测试被ignored，包括已知失败项；不是整体全绿。
- `scripts/stage.ps1 -Destination local/stage-p5` 成功；从stage/source独立manifest执行离线all-targets check成功，无Codex源码路径依赖。stage/bin/helper无参数启动按协议返回2，未启动业务。全部stage文件SHA256核对通过。
- 94个Windows依赖的许可库存与Cargo.lock哈希吻合，149份唯一许可/NOTICE文本（148份registry原文加共享MXC文本）哈希核对通过。原件使用Git属性保留字节，不因CRLF重写上游文本。

`local/stage-p5` 是此前源码快照，不作为最终可用包或安全验收产物；新增失败不会被旧快照的构建成功覆盖。

## 验收标准纠正后的复验

用户明确移除“所有硬链接名字必须拒绝”的额外标准，撤销此前由该标准造成的阻塞；上节失败为历史记录，不是当前验收要求。生产实现未变。

- `scripts/verify.ps1 -Offline` 通过：fmt、all-targets check、11 项普通测试；7 项显式进程测试仍默认 ignored。
- 经授权宿主运行 `cargo test --locked --offline --test execution native_outside_grant_and_explicit_alias_conflict -- --ignored --nocapture --test-threads=1`：1 项通过。保留越界写入拒绝，并验证明确列出的 RW alias 与 deny 原文件冲突被收紧。旧的未列出 alias 场景观察仍保留在调查报告，不再要求其必须被拒绝。
- 本轮未重跑全部原生测试，IPv6、真实 MXC 父宿主硬退出、独立交付实际 workload 等缺口仍按 STATUS 跟进。

## 最终独立验证与 CodebaseAgent 接入（覆盖前述对应缺口）

用户授权完成剥离接入后，模块保持独立维护，新增应用薄适配与内部工具夹具，默认模型工具没有增加 Shell 或写入。Windows 宿主环境仍需实际支持 PSEC；真实运行均使用本工程自有进程/目录与本机监听器，经工具授权执行，未更改系统设施或权限。

### 独立模块

- `scripts/verify.ps1 -Offline`：fmt、all-targets check、11 项普通测试通过；显式原生测试默认 ignored。
- `cargo clippy --locked --offline --all-targets -- -D warnings` 通过。
- 使用测试变量 `MXC_TEST_NONLOOPBACK_ADDRESS` 指定本机已有 IPv4 地址，运行 `cargo test --locked --offline --test execution --test parent_death -- --ignored --test-threads=1`：8 项执行测试及 2 项父死测试全部通过。
- 新增证据：IPv6 loopback 三模式、普通/大小写/扩展只读文件路径、显式别名冲突、真实 MXC 父宿主硬退出后根进程及后代的精确句柄均结束。原生父死测试未单独握住 helper 句柄，mock 父死测试有 helper/后代证据；不据此宣称精确创建/恢复间竞态已覆盖。
- 本机网卡地址监听器下 Allow/HostLoopback 可达、Deny 连接失败。首次错误地将 HostLoopback 预期为仅 127/8 或 ::1 被本次实测纠正，生产映射未改。固定 MXC `docs/sandbox-policy/0.8.0/networking/networking.md:106` 定义 container↔host 能力覆盖 default；`docs/process-container/networking.md:109` 及 `base_container_helpers.rs` 映射独立 networkLoopback capability/MXC-Loopback peer。该本机测试不能证明外部目的地通信被允许或拒绝。

### 应用生命周期与真实调用

- CodebaseAgent 加入 Windows-only 独立 path 依赖；各自 workspace/lock 保持独立，没有 Codex 源码或安装依赖。
- `cargo test --locked --offline --lib`：238 项通过；随后新增 helper 缺失及拒绝分类两项测试，`cargo test --locked --offline --lib restricted_execution` 5 项全部通过。`--lib managed_tests` 3 项通过，覆盖提前结果仍占位、shutdown、complete 后 panic 和显式 quarantine。
- `cargo test --locked --offline --test tool_execution_lifecycle --test turn_cancellation --test parallel_tool_scheduling --test coordination_tools`：23 项通过，保留普通 Worker 及旧取消/并发行为。
- `cargo test --locked --offline --bin codebase-agent`：521 项通过，15 项原有显式测试 ignored。
- 应用 `cargo fmt --all --check` 通过；`cargo clippy --locked --offline --all-targets` 成功但有原有警告。严格 `-D warnings` 未通过，涉及原有嵌套 if、返回语句、类型复杂度、锁跨 await、参数数量等；本轮未清扫无关代码。新增 test-module 位置警告已修正，最终适配无新增 Clippy 诊断。
- 设置测试专用 `MXC_TEST_HELPER`、`MXC_TEST_FIXTURE` 绝对路径，执行 `cargo test --locked --offline --test restricted_execution_mxc -- --ignored --nocapture --test-threads=1`：1 项真实 Agent 集成通过，覆盖 echo 参数/环境、业务 exit 1、hold 超时，资源确认后 runtime 归零，每次仅一份 Call/Output。
- 确定性替身验证未确认超时/查询失败提前反馈但不释放容量、Exclusive 拒绝、取消及时结束 Turn 且迟到清理不改 History。启动不确定与 managed panic 保守 quarantine，不把终止请求当作回收确认。

### 部署、来源与许可

- `scripts/dev-install.ps1 -InstallRoot ../RestrictedExecutionMxc/local/cba-install-final -NoPathUpdate` 实际构建并安装成功；应用和 helper 各用自己的锁文件。PATH 未修改，原全局安装仍优先是预期的隔离验证结果。
- 安装器脚本测试通过，包括 helper 构建失败、缺失产物/NOTICE、替换失败回滚、Release/SkipBuild、许可树与 PATH/cwd 隔离。
- 将编译出的集成测试 exe 放入隔离安装的 bin，设置 `MXC_TEST_USE_INSTALLED=1`，从 AgentLab 顶层运行具名真实测试：1 项通过。证明 `current_exe` 相对 helper 解析，不依赖 cwd/源码位置或 PATH。
- 模块重新构建 helper/capabilities，`stage.ps1 -Destination local/stage-integration-verified` 成功。`verify-deployment.ps1 -StageRoot local/stage-integration-verified -Offline` 核对 696 个文件哈希，并使用包内 helper 通过参数、exit 1、双路 256KiB 输出截断和资源回收测试。
- 从该包的 `source` 目录，指定独立 target 缓存运行 `cargo check --locked --offline --all-targets` 成功，无 Codex 路径依赖。最终文档包 `local/stage-final` 使用相同构建产物，文档更新不改变上述运行代码。
- 独立 94 项依赖库存保留；另新增 CodebaseAgent 解析的 MXC 闭包：含 adapter 共 101 节点，26 项版本/新增差异，170 份许可原文哈希，缺失 0。消费者 Cargo.lock 字节由 `.gitattributes` 保留，避免检出换行改变记录哈希。

明确未承诺/未覆盖：完整 Codex 权限语言、PTY/后台服务、非 Windows 运行、外部网络与所有 DNS/入站组合、UNC/junction、精确创建/恢复间父死竞态。没有将这些项目的未覆盖冒充通过；本轮选定的显式策略独立执行与内部应用接入已有技术证据。完整 0009 产品及学习理解验收另行开展。
