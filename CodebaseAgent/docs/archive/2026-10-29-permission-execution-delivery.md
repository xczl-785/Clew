# 0009 基础权限执行：P0–P3 技术交付

2026-10-29。用户在方案与渐进计划后批准按工作节奏连续实施。本文保存本次截止点的实现与验证；当前动作归 STATUS，不表示完整 0009 或 0008 已完成。

随后模块迁入 `crates/restricted-execution-mxc`；本文的独立工程路径、staging 和哈希仍是原交付时的事实，不改写为迁移后的验证。当前结构与后续复验见[内置 crate 记录](2026-10-29-mxc-workspace-integration.md)。

## 结果与责任

| 阶段 | 交付 |
| --- | --- |
| P0 | 独立模块 opt-in 卷只读物化能力，Windows 卷发现、展开、原生对象归一化；保持旧显式模式；提交 `16971b4` |
| P1 | 应用 permissions 配置、后端无关有效权限、workspace/temp/metadata/gitdir 与宿主文件保护，严格拒绝无法保真表达的规则 |
| P2 | Windows 正常模型 `run_command`、固定解释器和环境、managed Worker/History 接线、父子继承、恢复重新计算权限、界面本地摘要 |
| P3 | 原生命令边界、取消/超时/截断/部分副作用、会话回归、别名解析、整体回归、日常安装及安装后原生复验 |

分工：mxc_fit 负责 P0，permissions 负责权限模型/别名回归，command_tool 负责工具入口和原生命令测试；主方维护应用接线、契约、集成与交付。未修改旧仓库工具的秘密排除，未引入审批/授权复用、PTY、后台会话或编辑工具。

## 验证证据

- 全工作区串行回归：53 组结果，1037 通过、0 失败、21 ignored；日志 `local/permission-regression.log`。使用隔离 `LOCALAPPDATA=local/permission-regression-appdata`，不触碰真实用户配置。第一次默认受限环境运行 CLI 用例因无法写真实日志目录产生额外 stderr，改用隔离目录后通过。PowerShell 将 Cargo stderr 格式化为 NativeCommandError，汇总以各测试套件真实结果为准，不把包装器状态当测试失败。
- 最终大小写边界修正后：`cargo test --locked --offline --lib permissions::tests -- --test-threads=1` 14 通过；`--test permission_boundaries` 3 通过。新用例先失败再修正；未修改系统大小写敏感设置。普通 NTFS 大小写与 junction/gitdir 别名回归通过；不宣称已验证所有大小写敏感目录的原生行为。
- `tests/run_command.rs`：2 个普通测试、3 个显式原生测试，5 通过；原生覆盖工作区写/外部读，外部写/deny读/只读及 `.git` 写拒绝，exit 7 与已有报告保留，输出截断，超时，以及观察到实际启动后取消、唯一 Output 和执行域回收。
- 安装后令 `MXC_TEST_HELPER=C:/Users/Admin/.cargo/bin/mxc/0.1.0/mxc-helper.exe` 再跑 `cargo test --locked --offline --test run_command -- --include-ignored --test-threads=1`：5 通过，2.46 秒。原生运行经工具自动审查在宿主执行；嵌套沙箱曾明确返回 backend_unavailable，没有修改或回退权限策略。
- `model_runtime` 与配置回归包括新会话重新读取、删除配置回默认、无效配置失败、子方继承冻结权限、仓库配置拒绝及宿主辅助文件保护。最初并行 model_runtime 日志捕获用例有一次失败，完整串行回归通过；不掩盖原先并行日志测试的不稳定性。
- `cargo fmt --all -- --check`、文档链接与 diff 检查通过。`cargo clippy --locked --offline --all-targets` 退出 0；已有生命周期/类型复杂度/旧 UI 等告警仍存在，严格 `-D warnings` 不是通过状态。本轮新权限测试的一处 clone 告警已修正，不借此清理无关代码。
- P0 独立模块：14 宿主测试、18 helper 测试，两种构建严格 Clippy 通过；9 项原生 execution + 2 项父死回收与 junction 拒读通过。详见[模块证据](../../crates/restricted-execution-mxc/docs/readonly-volume-snapshot.md)，数字存在覆盖关系，不相加宣传。

## 轻量复核中的实际修正

1. 上游注释声称新建卷根直属目录不获权，最小 root-only 原生诊断显示当前宿主仍可读。文档改为“启动时生成授权集合，不承诺动态拒读”；外部写和 deny 仍验证拒绝，未扩大产品写边界。
2. 删除配置后，新会话不能回退到旧启动权限，改用默认权限；已有父子会话仍保持其冻结快照。
3. 自定义配置的备份、临时、锁和模型记忆文件也纳入宿主写保护。
4. 畸形/无法解析 gitdir 明确失败；gitdir 覆盖整个可写根、deny 内重新开放、无法确认同对象的大小写歧义规则均拒绝，不能假装与上游任意规则等价。

## 安装与产物

通过 `scripts/dev-install.ps1 -NoPathUpdate` 日常入口完成 debug 安装，依赖缓存齐备后以离线模式完成。未修改用户配置和 PATH。

| 安装产物 | SHA-256（与构建产物一致） |
| --- | --- |
| `C:/Users/Admin/.cargo/bin/codebase-agent.exe` | `cb4279357863980b26376953096bb257e430cfeebe4e76fdeb04b126e46594cd` |
| `C:/Users/Admin/.cargo/bin/mxc/0.1.0/mxc-helper.exe` | `41dfebc77683d844ec4c109415962c4aaa8e27beda36cb2b2d4c6a3d3721f4a0` |

独立模块新 staging 为 `RestrictedExecutionMxc/local/stage-volume-p0`，由 stage 脚本复制源码、现有产物和许可并生成清单；旧 stage-boundary 包不含本轮能力。staging 复制不冒充运行验证，实际运行证据见上文。

Git 交付：P0 `16971b4`、CBA `0a03dff`。首次推送因目标分支未明确授权被自动审批审查拒绝；用户随后明确批准，两个提交已推送至 `origin/master`。本机安装与远端提交分别验证，不将推送当作用户体验验收。

## 验收边界与下一步

用户体验及机制理解待复核；可从“在当前工作区生成报告并读取一份外部资料”的正常场景开始，再观察只读/deny 与取消结果。真实模型线上体验不是本次确定性测试的替代，尚未代用户进行线上模型试用。

UNC、断开盘、新挂载卷、域名代理与所有平台组合未完整验证；本轮 Windows 本机证据不外推。审批、全权限产品选项与旧工具排除迁移仍后置。P0–P3 基础闭环技术交付后不自动启动这些专题，也不提前关闭整个 0009。
