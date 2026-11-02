# 受限命令与权限

Windows 应用会话提供模型工具 `run_command`。权限由宿主应用配置和绑定工作区决定，经独立 MXC helper 执行；库调用者使用普通 `ToolRegistry::new` 时仍只有原有读取工具，须显式注入命令能力。

## 使用与配置

在工作区启动正常 CBA 会话后，可要求 Agent 生成工作区报告、运行检查或读取外部资料。工具参数为 `command`、可选 `cwd`、可选 `timeout`（秒，默认 30，上限 120）。解释器是系统 Windows PowerShell，非交互模式；没有审批、提权或裸跑回退。界面打开会话时显示权限摘要，工具详情展示实际输出与失败事实。

宿主 `config.json` 的示例（完整示例见项目 config.example.json）：

```json
{
  "permissions": {
    "profile": "workspace_write",
    "include_temp": true,
    "network": "deny",
    "readonly": [],
    "readwrite": [],
    "denied": []
  }
}
```

路径列表只接受绝对字面路径，不支持 glob。默认广泛读取、工作区和系统临时目录可写；默认元数据和应用自身文件受写保护。额外 write/read/deny 按约定优先级计算，不能保真表达的嵌套规则会拒绝。`network` 可由宿主设为 `deny` 或 `allow`，模型不能改动；此配置不是全权限模式。

配置须位于目标工作区之外。新建/重新打开会话读取当前配置；当前会话和其子 Agent 保持冻结权限。删除配置后新会话使用默认权限，不复用旧授权。父会话重建后权限不同，会先关闭旧协作组。模型服务切换不会将 History 变成权限来源。

Windows 原生读取实际范围可能涵盖启动后新建的目录；“启动快照”指生成授权集合的时点，不构成新目录拒读承诺。只读、deny 与写范围分别由后端限制。只读目录不是保密目录；需要拒读时使用显式 deny。

沿用用户确认的 Codex 实测行为：命令启动时缺失的 readonly 路径允许首次创建并写入；启动前已存在的对象只读。权限层保留根直属四类元数据规则，不增加缺失 readonly 转 deny 的后端转换。不要将这条存在性边界误用于显式 deny。

## 边界与兼容

- 仓库工具保持只读及仓库范围限制，通过 RepositoryAccess 消费与命令相同的有效权限；无命令时同样检查 deny。不再按 `.env`、key/pem 等名称独立禁读，元数据只读也允许读取。命令由 MXC 限制进程，宿主读取由访问层落实权限，二者执行机制不同。
- stdout/stderr 每流保留最多 2048 字节并继续排空，结果携带截断、真实退出/停止原因和资源回收事实。结果不是“全部副作用已回滚”的保证。
- UTF-8 初始化先于用户脚本解析，中文 ParserError 也纳入回归；截断显示省略末尾半个 UTF-8 字符，其他非法字节不隐藏。实现和证据见[解析与截断修复](../archive/2026-10-29-parser-output-fix.md)。
- 取消、超时、helper 丢失沿既有执行域监管；清理未确认保留占位。恢复不重放旧命令。
- 命令后端仅Windows实现；无PTY、交互输入、后台会话、授权复用和自动审批。独立的宿主文件编辑入口见[文件编辑与差异](coding-edits.md)，不由命令沙箱自动覆盖。
- 畸形/无法安全解析的 gitdir 指针会拒绝建立权限，而非忽略保护。deny 子树内重新开放，以及不能证明同对象的歧义大小写规则不支持。
- UNC、断开映射盘及新挂载卷未获完整原生验收；不把普通路径测试推广成这些环境已验证。

## 责任与验证入口

人工/Agent 试用按[0009 命令测试清单](../guides/permission-command-checklist.md)记录。cwd 表示与中文异常编码的历史复现见[反馈分析](../archive/2026-10-29-command-feedback-diagnosis.md)，后续修复及验证见[兼容修复记录](../archive/2026-10-29-command-compatibility-fix.md)，当前进度只看 STATUS；前次基本闭环通过不能代替此次修复验收。

`permissions.rs` 负责规则；`SessionFactory` 负责配置和继承；`tools/run_command.rs` 负责工具参数与请求映射。`windows_powershell.rs` 负责解释器、环境白名单、UTF-8 初始化和已授权 cwd 的 shell 兼容表示，不改变权限路径。`restricted_execution.rs` 复用 Worker，并依据结构化结果补充诊断说明；内置 `crates/restricted-execution-mxc` 拥有 Windows/MXC 转换和进程。模块与应用共用 workspace 和锁文件，构建仍分应用、helper 两次调用，以保持宿主不依赖 SDK。

工具结果的 `diagnostic` 与启动错误 `error.message` 用于解释已有事实，原始 fact/rejection/exit 与清理字段继续保留。命令非零退出、stderr 文本和沙箱启动拒绝分别看待；不按关键词自动归类。PowerShell 默认 UTF-8 初始化也不代表所有外部程序编码和脚本覆盖场景都已解决。

确定性测试入口：`permissions::tests`、`windows_powershell::tests`、`restricted_execution::tests` 的结果诊断测试、`tests/permission_boundaries.rs`、`tests/run_command.rs` 普通测试、`model_runtime::tests::session_permissions_reload_for_new_session_but_children_inherit_parent`、`repository_configuration_cannot_grant_session_permissions`。原生测试：设 `MXC_TEST_HELPER` 后显式运行 `tests/run_command.rs` 的 ignored 用例；需支持 MXC 的宿主环境，嵌套沙箱可能返回 backend_unavailable。测试入口存在不代表此次修复已经通过验证，具体结果见修复记录。

现行行为归[权限执行契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)，固定版本来源与原方案差异见[历史提案](../archive/2026-10-29-permission-execution-proposal.md)，模块原生证据见[只读卷快照报告](../../crates/restricted-execution-mxc/docs/readonly-volume-snapshot.md)。当前交付进度和待用户复核项归 [STATUS](../STATUS.md)。
