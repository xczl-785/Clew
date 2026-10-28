# 2026-10-28 验证记录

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
