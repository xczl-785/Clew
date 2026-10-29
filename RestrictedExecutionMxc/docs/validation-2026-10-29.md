# 复用修正验证记录

2026-10-29。对应[忠实度修正计划](extraction-fidelity-review.md)。生产行为变更面仅为 launcher 采用 Codex 来源的属性组件；Job 只有解释注释，执行生命周期、控制帧、helper、请求策略、依赖与锁文件未改。新增测试独立于摘取文件。

## 已取得证据

- 上游固定 blob SHA-256 与裁剪清单见 SOURCES；脚本按声明裁剪后与本地组件比较，统一换行后保留源码完全一致。只读 subagent 复核未发现阻塞问题：属性 backing vectors 及实际 Job/pipe owners 覆盖 CreateProcess 调用，失败仍立即返回。
- 模块 `cargo fmt --check`、`cargo check --locked --offline --all-targets`、`cargo clippy --locked --offline --all-targets -- -D warnings` 通过。
- 原 11 项普通单测通过；新增后 `cargo test --locked --offline --lib` 共 13 项通过。新增两项分别验证容量不足的属性更新失败后可释放/重建，以及有效 event 句柄冒充 Job 时 CreateProcess 拒绝创建；不把它们描述为穷尽分配失败或泄漏证明。
- 沙箱内普通 Job mock 清理通过；原生夹具运行报告 BackendUnavailable，整组未通过；其中 host-interface 夹具还缺专用地址输入。本轮未将该运行记为原生通过，也未为无关网络矩阵重配环境。
- 在宿主重跑受影响夹具：`native_arguments_and_business_exit`、`native_output_cancel_timeout_and_descendant_cleanup` 均通过；`parent_death` 两项全部通过，覆盖 mock 与真实 MXC 父死后的 helper/后代结束。
- 新构建 `local/stage-reuse-verified` 核对 700 个文件哈希；`verify-deployment.ps1 -Offline` 使用包内 helper 的实际 smoke 通过，包含参数、业务 exit 1、双路大输出和回收。
- 从该包 `source` 目录设置独立 target 缓存执行离线 all-targets check 通过。测试不依赖 Codex 源码目录。
- 应用定向回归前默认缓存缺 MXC，模块缓存缺应用 registry 依赖。按已有锁文件 fetch 到模块 `local/cargo-home` 后继续，未修改全局配置或锁文件；此后应用验证使用该缓存。
- CodebaseAgent `--lib restricted_execution` 5 项及 `--lib managed_tests` 3 项通过。
- 应用 `tool_execution_lifecycle`、`turn_cancellation`、`parallel_tool_scheduling`、`coordination_tools` 共 23 项通过；真实 `restricted_execution_mxc` 集成 1 项通过，使用新 staging helper，覆盖 Agent→Worker→MXC→History 的 echo、业务 exit 1 与超时。
- `dev-install.ps1 -InstallRoot ../RestrictedExecutionMxc/local/cba-install-reuse -NoPathUpdate` 构建并安装成功；从 AgentLab 顶层运行安装 bin 内的集成测试程序，设置 `MXC_TEST_USE_INSTALLED=1`，真实测试 1 项通过，验证自动 helper 定位。未修改 PATH 或日常全局安装。
- 最终文档包为 `local/stage-reuse-final`；只更新文档快照，使用与已测试包相同的 helper/capabilities 构建产物。

## 覆盖边界

本轮未做属性初始化内存失败注入、额外可继承 sentinel 句柄排除的独立动态测试、精确创建/恢复间父死竞态注入。白名单设置及失败传播已静态复核；不能据此宣称所有竞争窗口已经穷尽。协议和 Job 保留决定来自源码与维护成本对照，不伪称已经验证过被否决的替代实现。策略/网络完整矩阵沿用此前记录，本轮只重跑受影响路径。
