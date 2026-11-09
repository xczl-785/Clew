# 2026-11-09 Deferred 核查

本记录保存用户本轮选择和恢复详情延期的核查依据；当前动作归 [STATUS](../STATUS.md)，剩余延期归 [DEFERRED](../DEFERRED.md)。

## 全局权限初值设置

用户选择增加全局 `permissions.mode` 的设置入口，并明确本进程临时默认继续优先；只增加全局设置入口，不改变 `/permissions`、空白页显式选择及已有 Thread 的权限语义。技术实现与本机安装已完成，用户体验尚未确认。现行入口与行为见[权限指南](../guides/permission-approval.md)，不将技术验证替代产品验收。

入口复用设置菜单、权限选择面板和ConfigStore保存链路；全局值仍保存于选定应用配置的`permissions.mode`，不迁入语言偏好文件。选择Auto不要求当前存在reviewer，实际新建会话沿原准入处理；Full Access保留独立确认。保存冲突或写入失败不发布新值，成功反馈明确其全局范围。

验证结果：

| 检查 | 结果 |
| --- | --- |
| 设置面板 | 7通过，覆盖三语、Full确认与Esc返回、语言页返回后二项键鼠及40×12窗口 |
| 权限面板及优先级 | 32通过，1项既有导出测试忽略；覆盖Thread/空白显式/进程临时默认保留、全局值重载及失败不发布 |
| 国际化 | 8通过 |
| 全局配置保存 | 1通过，保留其他字段，拒绝外部冲突且不覆盖外部文件 |
| 格式及差异 | `cargo fmt --check`、`git diff --check`通过 |

以上为48个独立通过测试；额外按`global_permission`过滤执行的3项与表内重叠，不重复计数。测试先确认设置第二项的行为失败，再接入实现。未运行全套Cargo测试、参考仓库测试或真实模型；真实终端用户体验待确认。

日常构建安装入口`scripts/dev-install.ps1`成功，更新本机`C:\Users\Admin\.cargo\bin\codebase-agent.exe`。产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与安装文件SHA-256一致：`5488BC8D306540321C92426799EF224931575B2C80CC41FE2EF6BBE573DA00BE`。这些绝对路径只用于本机交付追溯，不是产品配置或运行依赖。

## 移除恢复修复详情展示候选

2026-09-21 的 `df30491a230c453098e72a6d7534f34d679b86b7`（`docs: clarify practice 0003 handoff candidates`）首次在当时 STATUS 的 0003 候选表登记此项。原范围是“面向用户汇总本次恢复实际执行的尾部截断、补写和损坏诊断”；启动条件是“用户需要诊断损坏 Thread，且现有状态标记不足以定位原因”。它不是已经复现的功能缺陷，也不是必须补齐的交付义务。2026-11-04 的 `469b9e1` 将其整理进独立 Deferred 注册表。

本轮静态核对发现：

- `src/thread_store.rs::JsonlThreadStore::open` 已报告本次实际执行的 `TailBytesDiscarded`、`CallOutcomeUnknownRecorded`、`InterruptedRecorded`。
- `src/tui.rs::TuiState::with_preferences` 已将这些报告投影为对话中的本地恢复消息，具体终态还保留在恢复历史中。
- `src/tui.rs` 的 `recovery_actions_remain_public_without_a_diagnostic_panel` 已覆盖恢复动作无需独立诊断面板也能公开显示；本轮只读核对，未单独运行该测试。
- [持久契约](../contracts/PERSISTENCE_CONTRACT.md#persistence-and-recovery)已经要求实际恢复报告不回流模型，不将 UI 诊断当作模型事实来源。

用户认为现有对话信息已经足够，并授权核实后在没有独立需求时移除。本轮未找到现有展示不足以处理的具体损坏样本，因此从当前 Deferred 索引及正文移除此候选；不新增面板、摘要通知或模型提示，也不删除已有恢复动作展示、错误提示及持久恢复契约。旧归档保持历史原貌。

后续若出现具体无法诊断的恢复问题，应围绕新样本判断缺口，不从该旧候选自动重启功能建设。

## 两项只读调查

- [Codex 项目规则发现与 CBA 候选方案](../research/2026-11-09-project-rule-discovery.md)：自定义根标记和 fallback 名称，仅调查与提案，未实施。
- [Codex @ 文件候选忽略策略](../research/2026-11-09-at-file-ignore-policy.md)：区分候选过滤、路径引用与读取权限，仅调查与建议，未改变 CBA 行为。
