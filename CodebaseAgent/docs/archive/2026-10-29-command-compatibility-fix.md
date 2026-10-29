# 命令兼容与失败说明修复（2026-10-29）

用户批准修复[试用反馈](2026-10-29-command-feedback-diagnosis.md)，要求保持层级边界。目标是普通 Windows cwd 可被 PowerShell/.NET 正确使用、中文错误可读、失败解释不冒充沙箱拒绝；不改变授权、MXC 策略或执行生命周期。

## 职责与实现

| 所有者 | 本次职责 |
| --- | --- |
| `src/permissions.rs` | 原有规范路径、授权范围和 cwd 校验，未修改 |
| `src/windows_powershell.rs` | 新增独立 shell 准备模块：系统绝对解释器、环境白名单、兼容 cwd、UTF-8 初始化；不引用权限或 MXC 类型 |
| `src/tools/run_command.rs` | 校验工具参数，先获得已授权 cwd，再组合 shell 准备结果与原有策略请求；补可读参数失败说明和工具描述 |
| `src/restricted_execution.rs` | 对已有事实添加 `diagnostic` 和 `error.message`；不修改 fact/rejection/exit/stop/reclaimed 或成功判定，不读取 stderr 关键词猜测拒绝 |
| MXC crate | 策略、协议及执行实现未修改 |

沿用 Codex 的设计思路：`dunce::simplified` 仅应用于交给 shell 的 cwd；保留权限路径与 policy_cwd 的规范表示。无法安全简化的 UNC、长路径、保留名等保持原样，不承诺旧 PowerShell 对这些路径都能操作。直接依赖已锁定的 dunce 1.0.5，未新增包版本或升级依赖。

宿主构造完整 argv，在脚本文本前初始化 `[Console]::OutputEncoding`，原脚本保持一个参数。没有复制 Codex 的 flag 识别器，因此 `-NonInteractive` 不会导致初始化被遗漏。未改变 `$ErrorActionPreference` 或用户退出逻辑；初始化后的脚本仍可覆盖编码，外部程序自选编码不由这一设置保证。

结果说明只解释现有事实。非零退出不自动意味着权限失败；空 rejection 也不证明没有运行中拦截。超时、取消或回收未确认时不会因为 root exit 0 就称为成功。

## 验证与交付

- 新增真实 `run_command` 回归先在旧实现失败：当前目录拼接后的 .NET 写入返回路径语法错误且中文异常乱码。修复后通过，覆盖中文、空格、单引号目录中的当前路径拼接、写/读/删，及无需模型初始化的中文 stdout/stderr/throw。
- 结果说明的两项新增单元测试先因缺失字段失败，修复后通过；测试保留原始事实、拒绝空值与未知回收语义。
- CBA 库回归 **260 通过**，涵盖 shell 准备、请求组合、结果和执行域回收等。
- `tests/run_command.rs` **6 通过**，包含全部显式启用的原生用例：新增兼容、限制与部分副作用、取消、截断、超时。
- `tests/permission_boundaries.rs` **3 通过**，涵盖大小写、junction、外部 gitdir 与受保护路径。
- `cargo fmt --all` 和差异检查通过；主开发安装脚本已构建并更新本机程序。共享锁变化后的模块许可 inventory 已核对闭包不变并更新哈希。

没有重复整个项目全部集成套件；本轮用库回归及直接受影响的原生/权限测试验证。用户 Agent 的真实使用复测仍单独进行，按[试用清单](../guides/permission-command-checklist.md)优先复测原三个反馈。整个 0009 尚未关闭。
