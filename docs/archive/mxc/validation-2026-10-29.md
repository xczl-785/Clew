# 复用修正验证记录

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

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
- Clew `--lib restricted_execution` 5 项及 `--lib managed_tests` 3 项通过。
- 应用 `tool_execution_lifecycle`、`turn_cancellation`、`parallel_tool_scheduling`、`coordination_tools` 共 23 项通过；真实 `restricted_execution_mxc` 集成 1 项通过，使用新 staging helper，覆盖 Agent→Worker→MXC→History 的 echo、业务 exit 1 与超时。
- `dev-install.ps1 -InstallRoot ../RestrictedExecutionMxc/local/cba-install-reuse -NoPathUpdate` 构建并安装成功；从 AgentLab 顶层运行安装 bin 内的集成测试程序，设置 `MXC_TEST_USE_INSTALLED=1`，真实测试 1 项通过，验证自动 helper 定位。未修改 PATH 或日常全局安装。
- 最终文档包为 `local/stage-reuse-final`；只更新文档快照，使用与已测试包相同的 helper/capabilities 构建产物。

## 覆盖边界

本轮未做属性初始化内存失败注入、额外可继承 sentinel 句柄排除的独立动态测试、精确创建/恢复间父死竞态注入。白名单设置及失败传播已静态复核；不能据此宣称所有竞争窗口已经穷尽。协议和 Job 保留决定来自源码与维护成本对照，不伪称已经验证过被否决的替代实现。策略/网络完整矩阵沿用此前记录，本轮只重跑受影响路径。

## 后续黑盒边界修正

用户在二次复核后授权修正宿主构建依赖泄漏与重复启动预检。此前段落为属性组件迁移基线，本节为后续最终实现证据。

- 增加应用回归：无效请求、编码超限、helper 缺失、存在但不可执行的 helper，均只输出一次且不留运行/quarantine 占位。旧实现先实测失败（最后一种情况 running=1，预期0）；新实现通过。应用 `restricted_execution` 5 项通过，其中不确定启动仍输出一次并 quarantine。
- 模块新增恢复失败测试：创建挂起的受控测试进程，以有效但错误类型句柄触发 ResumeThread 失败；返回 Unconfirmed，随后测试单独观察 Job 关闭后的退出。后来的观察不被冒充为失败返回当时已有的回收证据。
- 最终 `scripts/verify.ps1 -Offline` 通过：host-only 与 helper-backend 两种配置分别 all-targets check/test；宿主12项、后端14项单测（重叠测试不相加计算）；显式原生夹具仍 ignored。两种配置的 strict Clippy 均通过。
- 运行 `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-msvc --format-version 1`，分别从应用 manifest 默认配置、模块 manifest `--features helper-backend` 获取图。应用适配器闭包21节点，无 MXC/TraceLogging；helper95节点，去掉自身的94个 package/version 与原库存一致。应用锁只移除不再需要的节点与对应引用，没有升级依赖；模块锁字节不变。库存保留依赖边、实际 features 和 notice hashes，所有当前消费者 notice hash 复核通过。
- 构建边界不以全 features 一次编译代替；optional 包即使留在模块锁中也不意味着宿主实际编译。未测量最终 exe 链接集合或构建耗时收益。
- helper-backend 宿主原生验证：arguments/business exit、output/cancel/timeout 两项通过；parent_death 两项通过。策略映射搬移后相关单测通过，未重跑无关完整网络/路径矩阵。
- 应用 managed Worker 3项、生命周期/取消/并发/协调23项回归通过。安装脚本测试全套通过，并增加 helper 显式启用 feature、应用不启用该 feature 的断言。
- dev-install 在 `local/cba-install-boundary` 成功分别构建和安装 host-only 应用与带后端 helper，使用各自锁文件；未改 PATH/全局安装。真实 Agent 集成使用安装 helper 通过；将新集成测试 exe 放入安装 bin，开启 `MXC_TEST_USE_INSTALLED=1`，从工作区顶层实际运行同一测试也通过。
- `local/stage-boundary-verified` 的702文件哈希和实际 helper smoke 通过；部署测试使用 host-only 库。其源码目录分别以默认配置和 `helper-backend` 离线 all-targets check 通过。最终文档快照为 `local/stage-boundary-final`，二进制与实测包一致。
- subagent 对 feature、安装脚本及启动错误分界做只读复核，未发现阻塞。剩余精确父死竞态、额外句柄排除等覆盖边界沿用上节，未把它们写成已通过。
