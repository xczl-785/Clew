# Subagent M4：关系发现、显式继续与恢复收口

本阶段实施计划已结束，原场景、取舍和当时限制保留供追溯，不作为当前开工或安装指令。阶段证据见[交付记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-22-subagent-delivery.md)，当前状态见[STATUS](../../STATUS.md)，现行规则见[协作契约](../../contracts/SUBAGENT_CONTRACT.md)。

用户授权在M2/M3试用期间推进M4，可编译和测试，禁止替换日常程序。本计划结合software-architecture梳理职责及两个渐进增量，继承[协作契约](../../contracts/SUBAGENT_CONTRACT.md)。不增加专用UI、递归协作、可靠邮箱或自动任务重放。

## 对外行为

父会话重新打开后，list_agents只读发现同仓库、同父Thread的子关系。未加载子方显示Unloaded，不占驻留名额，不启动模型，也不写恢复修复事实。followup_task是明确继续入口：按容量重新准入，保留子Thread和历史、建立新Session，再提交此次新要求。旧工作、活动句柄及未消费邮箱不恢复。工具总数保持七个。

普通send_message对Unloaded返回明确错误，提示用followup_task继续；不暗中重建运行体或建立持久离线邮箱。interrupt_agent对未加载子方不加载、不执行。close_agent可关闭未加载子方；关闭与会话切换/退出卸载分别保存语义，关闭身份不可再恢复。

恢复使用已保存的子方模型身份（profile、service、model、protocol、reasoning），从当前配置取得可用接入及凭据，不保存凭据。配置缺失或模型身份改变时明确失败，不静默换成当前父模型；已驻留子方仍不热换模型。历史不兼容、文件占用、仓库/父关系不符或容量满均明确失败，不创建半运行体，不派工。恢复时的来源身份为旧Thread、新Session；真正开始新的要求前，底层Thread store按既有规则幂等修复Interrupted/CallOutcomeUnknown。

## 兼容边界

试用校正：保存的reasoning是创建时有效运行策略，可能来自界面偏好，不能与基础profile默认值直接比较。恢复固定service/model/protocol身份，以保存的reasoning按当前服务能力重新校验装配；不随后来父方或界面偏好变化。对应回归覆盖默认配置与有效档位不同的创建→卸载→继续，并检查真实请求档位。

M1–M3只保存子关系，没有持久区分显式关闭与卸载；不能凭文件存在、最后Turn终态或工具输出猜测。旧子日志可查看原事实，发现时标为不可恢复历史；恢复只接受有效M4生命周期元数据的新子方。元数据缺失/损坏同样拒绝恢复，不假定Open。现有JSONL格式不迁移，普通父会话与M3日常程序保持独立运行。关闭记录不删除历史。

同一名称恢复有歧义时要求使用子Thread ID，不任意选择；关闭后的新协作者仍使用新ID。历史文件不占名额；同父模型切换保留现有子模型，真正离开父会话收口运行体但不写永久关闭标记。

## 架构决策

- Thread store继续拥有对话事实、恢复校验和修复；ThreadInspection只增加已验证来源查询，不让发现操作调用有副作用的open。
- ConversationCatalog绑定的SubagentCatalog拥有子文件路径及版本化生命周期元数据。单个子方的sidecar记录可恢复登记、模型身份与永久关闭意图，不保存模型凭据、活动状态、任务或邮箱。沿用已有原子元数据写入/同步模式，避免应用与子Agent同时写JSONL。显式close先持久保存关闭意图再停止运行体；元数据失败不返回关闭成功。卸载不改永久关闭事实。
- SessionFactory增加受约束子恢复入口；先验证路径、文件、parent/id/repo和生命周期，再复用open及assemble_with_identity。恢复权限不能由模型传入任意路径扩大。
- SubagentRuntime提供恢复后空闲Agent的登记与常驻驱动，不复用“创建初始用户输入”冒充恢复输入。容量准入先于factory，followup仍以带来源协作消息进入公共循环。
- SubagentTools合并驻留和历史发现，负责显式继续的模型选择与组合；不新增业务调度器。恢复/close/创建共用短时登记边界，异步执行和关闭等待不持全组锁。

参照本地Codex `cb552fb7e` 的restore_v2_agent_metadata及V2 lazy load/TriggerTurn路径：关系恢复与运行体重建分开，legacy resume_agent不是必须新增的产品入口。本地刻意要求followup才重建，普通消息不隐式恢复，符合已确认“显式继续”的边界；Codex普通消息也可lazy load但不执行，这是明确保留的本地差异。Codex V2列表仅列live，本地通过同一list工具展示Unloaded是没有专用UI时的发现呈现，不新增恢复机制。模型身份保留对照spawn.rs的持久model/provider/reasoning恢复。Codex学习账本不修改。

## 渐进式计划

1. **可验证的恢复基础**：受约束关系发现、生命周期元数据、SessionFactory恢复与运行时空闲登记。测试只读发现、占用/越界拒绝、关闭事实、旧数据边界、新Session及无自动执行。
2. **七工具恢复闭环与总体验证**：list/跟进/普通消息/中断/关闭接入，真实本地HTTP gate验证重开父方后发现→显式继续→来源结果，关闭不复活、满额拒绝、损坏与中断恢复。集中轻量复核，更新能力文档和试用说明，定向及完整回归、编译但不安装，按已授权流程提交推送。

存储发现、运行时登记可独立分工，主Agent负责装配、工具和文档。共享文件明确所有者，两个增量之间不重复审批。风险复核重点为：发现误写历史、旧关闭身份复活、恢复错误父方、双实例持同一Thread、容量准入晚于模型启动、恢复触发丢失或旧工作重放。

## 交付约束

两个增量已完成：catalog与factory恢复、空闲驱动登记及七工具接线均有确定性测试；本地HTTP覆盖发现、显式继续、原历史与新来源、关闭不复活、容量与模型变化拒绝。崩溃样本验证发现不写入、显式修复幂等且真实输出不变。限定跨模块复核无阻塞问题；主package完整测试与独立协议package测试全部通过，普通cargo build通过。能力、契约、架构和试用指南已同步；具体交付与安装状态由STATUS维护。

测试使用临时配置/日志与本地模型服务，不访问用户正在运行的状态或凭据。不运行dev-install，不改`C:/Users/Admin/.cargo/bin/codebase-agent.exe`。技术验证、用户体验与安装分别记录；编译产物只留工程target目录，待用户以后明确要求才替换日常版本。
