# 受限命令与权限

Windows和Mac应用会话提供`run_command`、`poll_command`、`stop_command`、`read_command_output`、`wait_command`及三档权限审批。受限路径由宿主配置和绑定工作区决定，Windows经MXC helper、Mac经Seatbelt执行；Full Access明确使用无沙箱启动但保留执行监管。纯库默认仍只读，须显式注入命令与审批能力；平台实测限制只看STATUS和交付证据。

## 命令准入

Ask／Auto对普通命令直接在当前沙箱执行；已识别危险操作分别交人工／独立模型，Full Access对它们返回政策禁止。显式额外写根／联网等请求仍走资源审批，命令免审不等于无沙箱。PowerShell／POSIX常见复合与包装按有限规则分析，未知程序或无法完整解析的脚本保持完整调用fallback；可识别包装超过8层保守进入审批／Full拒绝。不提供持久前缀规则、规则绕沙箱或失败自动提权。政策原因与实际启动可在工具详情回执核对，已有会话批准不能覆盖Forbidden。当前具名验证入口见准入证据，规则权威仍为[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)。

## 使用与配置

`run_command`接收command、可选cwd、timeout（总执行秒数，默认120，上限86400）及yield_time_ms（单次观察1–30000毫秒）。未传yield保持同步；传入可返回process_id，后续poll/stop接收该身份及yield_time_ms（默认1000）。身份绑定Thread/Session，同Session跨Turn可续接，不是系统PID，不在重启后恢复。应用装配后的权限申请参数及`/permissions`操作见[审批指南](../docs/guides/permission-approval.md)，稳定规则见[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)。

长检查示例：`{"command":"cargo test","timeout":1800,"yield_time_ms":1000}`。取得process_id后以poll_command续取输出/终态，或stop_command请求停止。已确认启动并返回可续接身份的命令不占用普通工具许可，Agent 可在它运行时读取、编辑或验证；同步命令和未确认启动仍保留原保护，poll/stop不占普通Worker槽。三语活动摘要区分工具调用完成和进程仍在运行，详情保留原结果。

只需要等结束，用 `wait_command({"process_id":"command-…"})`。等待中不会因为没日志而反复打断当前轮。它返回确认终态或结束等待的原因；超时不杀命令。已经在后台、本轮有独立工作时可以先做其它事；正常结束后，符合条件的完成事实会回到原会话。长期开发服务可在启动时选 `completion: "notify"`：只更新后台活动，不因这条结果启动模型。

若只想立即对照原命令已有的结果，用 `read_command_output`。传 `{"process_id":"command-…","stream":"stderr"}` 看尾，或加 `"start_offset":4096` 从该位置读。每次最多 16384 原字节，实际返回按 JSON 转义预算裁剪；读取区间和保留区间随回执返回，不推进 poll，也不改变原命令状态。普通同步命令既有回执不变；无需把输出先写进工作区。

宿主 `config.json` 的示例（完整示例见项目 config.example.json）：

```json
{
  "permissions": {
    "mode": "ask",
    "profile": "workspace_write",
    "include_temp": true,
    "network": "deny",
    "readonly": [],
    "readwrite": [],
    "denied": []
  }
}
```

路径列表只接受绝对字面路径，不支持glob。受限基线默认广泛读取、工作区和系统临时目录可写，元数据和应用文件受写保护；额外write/read/deny按优先级计算，不能保真表达的嵌套规则拒绝。`network` 由宿主设为 deny／allow，只约束受限 Shell 命令；模型只能为具体命令申请动作级批准。MCP、插件和内置网页工具不使用这个设置。模式为ask／auto／full_access，旧配置缺mode默认ask。Full Access不保留原文件系统沙箱限制，不能用基线只读规则描述其真实边界。

配置须位于目标工作区之外，宿主资源基线仍由配置与绑定工作区生成；模式归属和恢复以[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)为准，不将全局新建初值或审批receipt当作已有Thread的模式来源。`/permissions`保存Thread自身选择并更新进程临时默认，退出不写全局配置；恢复已有Thread不改临时默认。`/settings` → “新对话默认权限”独立保存全局`permissions.mode`，不覆盖临时默认、空白页显式选择或已有Thread档位；Full仍需确认，保存失败不发布新值。模式切换使用同父子broker的版本化快照，旧待审请求和缓存失效，已接纳启动沿原快照运行。父会话重建后资源基线不同，先关闭旧协作组；仅同父模型切换可保留broker并更新reviewer。普通History和审批receipt不恢复具体动作授权。

选档、人工审批摘要/详情、Auto工具节点审查状态及回执细分标签由[TUI权限呈现](tui-conversation.md#权限选择与审批呈现)提供，操作见[审批指南](../docs/guides/permission-approval.md)。ToolRegistry把与执行准备同源的`PermissionRequestScope`和宿主命令风险附给显示层；这些呈现数据不产生授权，不能以脚本用途或原始扩权字段代替实际资源范围。实现与回归见审批呈现来源。

Windows 原生读取实际范围可能涵盖启动后新建的目录；“启动快照”指生成授权集合的时点，不构成新目录拒读承诺。只读、deny 与写范围分别由后端限制。只读目录不是保密目录；需要拒读时使用显式 deny。

沿用用户确认的 Codex 实测行为：命令启动时缺失的 readonly 路径允许首次创建并写入；启动前已存在的对象只读。权限层保留根直属四类元数据规则，不增加缺失 readonly 转 deny 的后端转换。不要将这条存在性边界误用于显式 deny。

Mac后端为[独立Seatbelt crate](../crates/restricted-execution-seatbelt/README.md)，固定Codex来源、裁剪和局部修正见[来源清单](../crates/restricted-execution-seatbelt/SOURCES.md)。Mac缺失readonly也阻止首次创建；`reclamation_scope=process_group`只确认原进程组、直接child与输出reader，不等同Windows的`job_tree`。主动脱组后代及宿主突然退出后的自动回收未承诺。

## 边界与兼容

- 仓库工具保持只读及仓库范围限制，通过 RepositoryAccess 消费与命令相同的有效权限；无命令时同样检查 deny。不再按 `.env`、key/pem 等名称独立禁读，元数据只读也允许读取。命令由平台沙箱限制进程，宿主读取由访问层落实权限，二者执行机制不同。
- 同步每流捕获最多16 KiB头部；内联结果按实际JSON转义长度控制约16 KiB目标预算，保留元数据后不超32 KiB；续接游标只推进实际交付的字节，stdout_chunk/stderr_chunk提供起止offset、available_end_offset和dropped区间，output_pending提示继续取。每层每流缓冲 64 KiB，溢出明确报告缺口；已交付字节若仍在同一保留区可按 ID 复读。退出与回收分开，停止不回滚副作用；最多保留32个身份，满额按创建顺序驱逐最老已确认回收的终态（含未读输出），不驱逐活跃/隔离命令；未读终态不阻止空闲卸载。
- UTF-8 初始化先于用户脚本解析，中文 ParserError 也纳入回归；末语句退出状态先保存，待对象格式化管线排空后才退出，避免命令退出0却仅有换行。截断显示省略末尾半个 UTF-8 字符，其他非法字节不隐藏。编码与截断的历史证据见解析与截断修复。
- 取消、超时、helper 丢失沿既有执行域监管；清理未确认保留占位。观察异常连续3次后请求停止，连续6次后隔离并结束观察线程；一次瞬时错误不会停止健康命令。恢复不重放旧命令。
- 后端支持Windows MXC和macOS Seatbelt及同生命周期的显式无沙箱启动。支持严格Session授权复用及独立只读模型reviewer；无PTY、交互输入或跨应用后台／具体动作审批恢复；已保存的显式命令规则独立加载，不恢复历史单次令牌或Session批准缓存。显式持久命令规则见[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md#显式命令规则)。Session替换请求停止，应用退出有界等待回收；取消续接观察不等于停止进程。独立编辑入口见[文件编辑与差异](coding-edits.md)。
- 畸形/无法安全解析的 gitdir 指针会拒绝建立权限，而非忽略保护。deny 子树内重新开放，以及不能证明同对象的歧义大小写规则不支持。
- UNC、断开映射盘及新挂载卷未获完整原生验收；不把普通路径测试推广成这些环境已验证。

## 责任与验证入口

审批控制面为`src/approvals.rs`，工具资源计划为`src/tools/approval.rs`，实际启动门禁为`src/tools/execution.rs`；模型reviewer复用Agent／Model／四只读工具，父子包装器转发授权准备。按主题定位的实现与具名回归覆盖准入、资源申请、最终门禁、模式持久与呈现来源；测试入口存在不表示本轮执行，也不能代替所有Provider真实判断质量或跨平台原生验证。

受限资源基线的人工/Agent试用按[0009命令测试清单](../docs/guides/permission-command-checklist.md)记录；三档与审批交互另见[审批指南](../docs/guides/permission-approval.md)。cwd表示与中文异常编码的历史复现见反馈分析，对应修复及验证见兼容修复记录。

permissions负责规则，SessionFactory负责配置/继承，tools/run_command负责参数与请求，windows_powershell负责解释器/环境/UTF-8与cwd兼容。restricted_execution复用Worker；其command_sessions子模块拥有宿主身份、有界输出和续接通知，worker继续唯一持有底层Execution。内置MXC crate拥有进程及增量捕获，helper协议不变。共享执行域独占时，Skills已有目录的自动重新发现延至回收后，确保父子后续Turn协调入口可达；显式读包仍受Worker限制。

工具结果的 `diagnostic` 与启动错误 `error.message` 用于解释已有事实，原始 fact/rejection/exit 与清理字段继续保留。命令非零退出、stderr 文本和沙箱启动拒绝分别看待；不按关键词自动归类。PowerShell 默认 UTF-8 初始化也不代表所有外部程序编码和脚本覆盖场景都已解决。

Mac验证入口：`cargo test --locked -p restricted-execution-seatbelt`（含原生临时夹具）、`cargo test --locked --test run_command_macos`（实际Agent工具续接与停止）、`permissions::tests::macos_missing_readonly_is_protected_before_first_creation`。应用接入回归还包括`model_runtime::tests::macos_commands_are_injected_for_parent_child_and_reopened_sessions`及`subagent_tools::macos_coding_tests`（实际spawn子方→Seatbelt命令→父wait，历史打开不重放）。Mac使用固定`/bin/sh -c`，平台策略嵌入应用，无需独立helper安装；Unix安装同时交付来源和许可。

确定性测试入口：`permissions::tests`、`windows_powershell::tests`、`restricted_execution::tests` 的结果诊断测试、`tests/permission_boundaries.rs`、`tests/run_command.rs` 普通测试、`model_runtime::tests::session_permissions_reload_for_new_session_but_children_inherit_parent`、`repository_configuration_cannot_grant_session_permissions`。原生测试：设 `MXC_TEST_HELPER` 后显式运行 `tests/run_command.rs` 的 ignored 用例；需支持 MXC 的宿主环境，嵌套沙箱可能返回 backend_unavailable。实际执行批次及覆盖限制见交付记录，不从测试入口存在推导已通过。

长命令回归入口：`restricted_execution::command_sessions::tests`（身份、保留上限、增量/UTF-8、停止/取消/超时/宿主丢弃、观察异常与结果容量）、`tools::execution::managed_tests::shutdown_waits_for_the_real_worker_exit`、`tests/command_skill_continuation.rs`（跨Turn、另一registry共享独占、压缩及回收后重新发现）、TUI activity两项command测试。原生`native_long_command_continuation_stop_and_incremental_output`包括125秒跨Turn、两段输出、真实停止、非零退出、活动期间读取及真实回收。

现行行为归[权限执行契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，固定版本来源与原方案差异见历史提案，模块原生证据见[只读卷快照报告](../docs/guides/mxc/readonly-volume-snapshot.md)。当前交付进度和待用户复核项归 [STATUS](../docs/STATUS.md)。

### 显式命令策略

规则引擎与用户级持久化由 `src/execpolicy.rs` 拥有；审批及启动分别由 `tools/approval.rs`、`approvals.rs` 消费。`clew policy check --rules ~/.clew/rules/default.rules -- git status --short` 是不执行命令的离线检查入口。加载错误、禁用/撤销与持久审批的共享语义只定义在[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md#显式命令规则)。定向回归为 `execpolicy::tests`、`tests/policy_cli.rs`，用户界面与真实stdio准入回归见 TUI/Desktop 能力。
