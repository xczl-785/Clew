# 模型接入生命周期交付记录（2026-11-09）

本记录保存本次实施的截止证据，不拥有当前阶段。当前动作见[STATUS](../STATUS.md)，行为归[模型服务规则](../../capabilities/model-services.md#行为规则)，原讨论与切片见[方案](model-access-lifecycle-plan.md)。

## 范围与基线

基线`1eec118`；工作区已有DEFERRED、STATUS、PRACTICE_PLAN及生命周期方案的本专题文档改动，均保留并纳入本次整理。用户明确接受SDK清认证断开、Custom编辑/删除、服务级隐藏/显示，并选择当前Turn不受干扰、每个主/子Agent实际执行新Turn前读取配置。未实施原停用/启用、活动使用者登记、即时撤销或手动待应用建议。

## 实现结果

- 核心Agent通过PreparedTurn同步准备模型与压缩器、容量、请求时限、用量身份，保持Thread、历史及工具执行域；失败不调用旧模型、不提前记录新问题，修复后可再试。
- TurnModelSource每轮重新读取选定文件/原profile和真实认证值；文件字节相同而凭据值变化也更新。文件原reasoning与工作策略分别记录，文件策略变化不被旧偏好覆盖；新轮不改为最新默认profile，隐藏不拦运行。
- 主方、队列、初始/已有/恢复子方共用实际执行边界，当前轮内部Step、工具、重试、压缩与steering不刷新。旧文件恢复入口也接入实际模型展示和准备错误提示。
- 子方恢复同profile采用当前service/model/protocol，保持子方保存的明确reasoning并重新验证；历史与父子身份校验保留，不自动用父方/默认模型。
- 自动审批每Session绑定该轮reviewer，首轮也绑定；不改变共享broker策略版本或取消其他会话pending。broker复用后重新捕获实际审批Session。
- Provider F4断开SDK，或预览并确认删除Custom；F8隐藏/显示；隐藏仍在配置管理。Custom表单Ctrl+K清认证，普通空输入保留旧绑定。
- SDK none可保存但不能准备请求；断开保留profiles/default及共享凭据。Custom删除一次清service、全部profiles和命中默认，再精确清sidecar；清理失败可重载重试。新生成身份不复用删除后的数字ID，已有ID不迁移。

## 验证

- 测试先行：核心准备入口3项行为先红后绿；SDK未连接配置、Custom明确清认证也已取得预期失败证据。一次配置夹具缺容量字段属于测试setup问题，修正后再确认真正行为失败。
- `cargo test --lib -- --test-threads=1`：482通过，无失败/忽略；包括4项新轮准备及审批Session隔离/pending不失效验证。
- `cargo test --bin codebase-agent -- --test-threads=1`：729通过，20项既有忽略。新管理/配置/UI、模型运行与子方恢复等均在此组；分组数字不重复累加。
- 首次应用回归暴露2项旧“模型变化拒绝恢复”断言；按照已接受同profile采用新配置规则更新恢复路径与测试。随后1项运行层旧负例改为拒绝不同profile，保留身份保护；最终整组通过。
- `turn_model::tests`补充同引用key换值、坏配置失败、修复继续、隐藏但绑定不变、删除拒绝；核心可控模型验证同轮多Step冻结与子方followup边界。本机夹具/假key不代表真实服务连通性。
- `cargo fmt`、静态文档路径/UTF-8及`git diff --check`按最终改动检查。

未读取真实用户配置/密钥，未调用真实付费模型；未运行额外真实OAuth或全平台验收。用户体验与完整理解复核独立，不能从技术测试记为已确认。

## 日常安装

标准Windows脚本`./scripts/dev-install.ps1 -NoPathUpdate`成功，未修改PATH。实际`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与`C:/Users/Admin/.cargo/bin/codebase-agent.exe`的SHA-256一致：`AF0355B52702EA4D57737A0F536F6D04A4AAAE156E4991C23D8B051825BE6048`。未用另一个target/debug产物替代安装证据。

## 后续列表文案调整

用户体验后要求去掉SDK行末“未连接”，以没有连接勾选表达未连接。已移除该文案及三语无用资源；Provider配置32项通过、1项既有导出忽略。未改变认证、SDK断开或按轮读取逻辑。

本次重新标准安装成功，实际dev-install与安装文件SHA-256一致：`E947127140CB826DDDBD0B9321DDB1A84EBD22CD6F622102AF8C1EC2B6B67C32`。

## 用户验收与收口

2026-11-09用户在本轮安装及去掉SDK“未连接”文字后明确表示“通过了”，安排文档整理、提交和推送。本轮接入生命周期与列表调整按该确认收口；不把此结论扩大到Go/其他厂商生成质量、真实OAuth专项、全部平台或Rust控制流理解复核。

当前规则已吸收至模型服务/界面/协作契约，职责在模型接入架构，操作在接入指南，能力和源码/测试证据在model-services。原L0–L3方案移入archive，不再是当前工作入口。此轮文档整理只做静态校验，复用上述已执行测试与安装证据，不重跑Cargo。17份关联文档的490个本地链接/锚点检查无错误；检查器另将4个越出项目根的旧工作流/学习引用标为未验证，已单独核对四个目标文件均存在。UTF-8、Deferred索引47项及差异检查通过。
