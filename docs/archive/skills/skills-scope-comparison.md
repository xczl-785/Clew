# Skills 实践：功能面比对与已确认范围

> 历史材料：本实践已于 2026-10-27 结束。下文保留当时方案与取舍，不是当前实施指令；现行行为见 [Skills 规则](../../../capabilities/skills-local-packages.md#行为规则)，交付边界见[收口记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-27-skills-practice-closure.md)。

日期：2026-10-26。状态：用户已确认功能面范围；具体行为见已确认的[行为方案](skills-behavior-plan.md)，不代表已经实现。[Skills 延期事项](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/SKILLS_DEFERRED.md)唯一维护延期理由和重新启动条件。当前动作由 [STATUS](../../STATUS.md) 管理。

## 目标与基线

目标是在真实代码分析任务中可靠地发现、选择、读取和使用 Skill，并能够说明选中身份、实际读取内容、模型可见内容以及失败、取消、压缩、恢复后的行为。以 recovery-analysis 分析崩溃恢复为贯穿场景，用确定性测试验证接入，用真实任务比较方法效果。

本轮开始时 AgentLab Git 工作区干净。已静态读取请求组装、TurnInput、HistoryEntry、压缩和 ToolExecutor；未运行测试，不据此宣称基线全部健康。现有执行、取消、持久化和模型适配责任可沿用。具体不匹配包括：TurnInput 仅保存 ID/文本；请求由固定 instructions、History 和 tools 组装；仓库访问契约不允许读取仓库外 Skill。需要明确 Skill 资源访问与仓库访问的边界，不能放宽现有 read_file 的根目录限制。压缩和恢复需新增内容可见性语义，不能把“曾读过”当成“当前完整可见”。这些调整随接入实施，不以全工程整理为前置。

## 对照口径

对照对象是本机 Codex 学习仓库 D:/Program/codex，HEAD 为 `235e145d4b9136ebd5361480daa7f77dec4b399a`，核对时 Git 工作区干净。不是线上产品或所有客户端的功能保证。任务输入为该仓库 `docs/learning/practice/0007-skills-integration-lab.md`。

CodeGraph 尝试失败（unable to open database file），随后定向读取源码。证据等级：A = 本轮直接查看相关源码或测试定义，未执行；B = 任务书/课程依据，具体实现条件仍需在实施前核对。表中“本次”“Deferred”“不做”分类已获用户确认；“不做”表示本实践不以该能力为目标，不代表永久禁止。下表理由保留确认时的对照说明，后续延期生命周期以独立登记为准。

## 功能面清单

| ID | 功能面与 Codex 对照 | 本地建议 | 理由、差异或重新启动条件 | 依据 |
| --- | --- | --- | --- | --- |
| S01 | 用户、项目、额外根及插件等来源发现 | 本次：本地用户/项目/应用数据根/显式配置根 | 明确 cwd 与项目边界，不扫描任意目录；默认路径已确认，见 Skills 契约 | A：host_roots.rs |
| S02 | 项目祖先链与根内扫描 | 本次 | 从项目根启动不等于发现所有子模块的独立根；深度/数量预算待定 | A/B：host_roots.rs；任务书 §2.1 |
| S03 | SKILL.md 元信息与坏包诊断 | 本次 | 解析 name/description，坏包隔离；格式兼容细节实施前核对 | B：任务书 §2.1、§2.3 |
| S04 | 路径身份、发现路径与同名资源 | 本次 | Codex 合并按正文路径去重；本地同名不得静默覆盖 | A：host_merge.rs、selection.rs |
| S05 | 文本 mention 与结构化显式选择 | 本次 | Codex Core 先按结构化路径，再解析文本；本地精确选择绑定身份，歧义/失效明确反馈 | A：selection.rs |
| S06 | 模型按描述自主选择 | 本次 | 清单不等于已加载；用匹配与无关任务验证误触发 | B：任务书 §2、§7 |
| S07 | 禁用与 allow_implicit_invocation | 本次 | 禁用、仅显式和历史已读内容分别处理 | A：model.rs、selection.rs |
| S08 | 显式正文读取、注入与重复处理 | 本次 | 保留来源和读取失败；不得把失败说成已使用 | A：host_prompt.rs、session/turn.rs |
| S09 | references/scripts/assets 等包资源 | 本次：受控读取文本资源 | 相对包解析，不全部递归注入；读取脚本不等于执行脚本 | B：任务书 §2.3 |
| S10 | 正文、清单、工具输出与总上下文预算 | 本次 | Codex 部分 agent-plugin 正文截断并告警，其他来源不能概括成相同规则；本地建议完整接纳或明确失败，具体阈值待定 | A：host_prompt.rs；B：任务书 §3 |
| S11 | 多 Skill 组合 | 本次 | 支持多选与身份去重；不把加载顺序当成自动冲突解决规则 | B：任务书 §5.2 |
| S12 | Turn/Step、Steer、取消接入 | 本次 | 沿现有安全边界提交；读取期间取消和运行中新增要求均有确定性场景 | A：session/turn.rs 接入点；B：任务书 §2.4 |
| S13 | 文件变化、快照与刷新 | 本次：明确刷新边界 | 推荐新 Turn 或显式刷新重建清单，单次处理固定候选；正文读取保存实际内容，不绑定旧版本恢复指针，不覆盖旧事实 | B：任务书 §3、§4 |
| S14 | 文件监听、节流与缓存失效 | Deferred | 首先使用明确刷新；只有实测刷新成本或实时体验需求成立再引入监听 | A：skills_watcher.rs |
| S15 | 跨 Turn、压缩、重启后的可见性 | 本次 | 区分历史正文与当前文件；摘要不冒充完整正文；不得恢复时重放脚本 | B：任务书 §3 |
| S16 | Chat/Responses 请求承载 | 本次 | 共用领域语义，各协议正确投影；不直接复制 Codex 特有消息类型 | B：任务书 §2.4、§4 |
| S17 | 子 Agent 内容继承与自主发现 | 本次 | 分别验证历史、来源、实际读取能力；不假设父方加载即子方可用 | B：任务书 §5.2 |
| S18 | 按子 Agent 角色覆盖 Skill 策略 | Deferred | 本次先定义并验证现有子方配置继承；出现按角色限制的实际需求再扩展 | A：role_tests.rs 中角色禁用测试 |
| S19 | 使用事件与展示 | 本次：明确选择/读取结果 | 记录事实，不把使用事件当任务成功；现有观察通道不成为控制面 | A：core/src/skills.rs；B：任务书 §3 |
| S20 | 从任意 Shell 命令识别隐式调用 | 不做 | 当前没有 Shell；专门的资源读取入口可直接产生事实，无需命令启发式识别 | A：core/src/skills.rs |
| S21 | 插件归属统计、实验与审查消费者 | 不做 | 本实践无对应业务消费者；保留可追踪来源即可 | A：core/src/skills.rs；B：任务书 §4 |
| S22 | 候选变化同步、world state | 本次：必要变化可见；完整机制 Deferred | 先确保请求真实反映能力；多类动态环境状态确有共同需求时再评估统一机制 | B：任务书 §4 |
| S23 | AdditionalTools 增量工具声明与提示缓存优化 | Deferred | 不是读取 Skill 的前置；遇到工具动态扩展和可测缓存收益时核对协议/开关后实施 | A：top_level_tools.rs；B：任务书 §4 |
| S24 | agents/openai.yaml 的 UI/依赖/策略 | 本次：选定策略字段；完整兼容 Deferred | 不将该文件解释成创建 Subagent；精美图标、完整宿主元数据在出现消费者时再接入 | A：model.rs；B：任务书 §2.3 |
| S25 | 脚本执行、依赖安装、写入与权限审批 | Deferred：独立转型议题 | 需要另行确认执行能力与安全边界；本次遇到需求明确报告能力缺口 | A：session/turn.rs 依赖接入；B：任务书 §5.1 |
| S26 | 插件安装、市场与交付管理 | 不做 | 不建设插件平台；已在本地且显式配置的兼容包可按普通本地资源读取，不承诺插件语义兼容 | A：host_roots.rs；B：任务书 §5.3 |
| S27 | Executor/Cloud/Custom 等远端资源来源 | Deferred | 有具体远端来源后再实现 authority/package/resource 路由；本次不引入空泛 Provider 框架 | A：provider.rs；B：课程 0030 |
| S28 | Skill 清单、选择与诊断交互 | 本次：最小可用交互 | 展示来源、启用状态、失败原因；不复制 Codex 全部客户端界面 | B：任务书 §2、§7；本地产品建议 |
| S29 | 内置 Skill 编写、安装与管理产品 | 不做 | 只准备少量学习 fixture 与真实任务样例，不把本实践变为 Skill 商店/编辑器 | B：任务书 §6；本地产品建议 |
| S30 | 确定性验证及真实任务效果 | 本次 | 请求捕获、失败与竞态用确定性测试；模型选择质量与分析收益用真实任务观察 | B：任务书 §6、§7 |

## 源码定位

以下路径均相对上面的固定 Codex 仓库；A 级仅表示本轮读到实现/测试定义，不表示所有分支已审计或测试通过。

- `codex-rs/ext/skills/src/host_roots.rs`：来源根装配。
- `codex-rs/ext/skills/src/loader/host_merge.rs:228`：按正文路径去重。
- `codex-rs/skills/src/selection.rs`：结构化路径、文本、禁用与歧义选择。
- `codex-rs/skills/src/model.rs`：元信息、UI、依赖与隐式策略。
- `codex-rs/ext/skills/src/host_prompt.rs:69`：正文读取、按来源截断与警告。
- `codex-rs/core/src/session/turn.rs`：Skills/插件与依赖的 Turn 接入。
- `codex-rs/app-server/src/skills_watcher.rs:154`：事件过滤、清缓存与变化通知。
- `codex-rs/core/src/skills.rs`：显式/隐式使用事件与消费者。
- `codex-rs/core/src/agent/role_tests.rs:614`：子角色禁用 Skill 的测试定义。
- `codex-rs/ext/skills/src/provider.rs:82`：来源边界契约。
- `codex-rs/core/src/context/world_state/top_level_tools.rs`：哈希比较与 AdditionalTools。

## 行为方案与后续推进

推荐按“本地包与身份 → 输入/读取/请求闭环 → 动态变化与恢复 → 子方及交互 → 效果验收”组织实施；这只是依赖顺序，具体阶段在行为方案确认后确定。每两个阶段集中轻量复核，必要测试随切片执行。沿用工作区职责：Agent 起草完整行为，用户集中纠偏；不把每个内部技术选择变成审批。

行为对齐已完成：默认来源包含应用数据根 skills；压缩保留有界使用清单并核对失效，按需读取最新文件；显式指定的方法无法加载则停止后续采样并提示修正。具体行为见 [Skills 接入规则](../../../capabilities/skills-local-packages.md#行为规则)，实施映射与阶段见[行为方案](skills-behavior-plan.md)。

必须保护：失效显式目标不替换；Skill 不扩大仓库读取或执行权限；当前版本不冒充旧历史；接纳不等于采样；事件不等于成功；取消后晚到结果不注入后续 Turn。相应场景进入已确认范围的验收。
