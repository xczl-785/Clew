# 008 建议范围与 Codex 编码能力对照

008所选范围已于2026-11-02验收收口，见[结果与验收边界](2026-11-02-coding-practice-closure.md)。下文保留当时的范围选择与固定版本对照，不是后续当前能力清单。2026-11-03用户已启动四项后续，比较及验收设计见[后续方案](coding-followups-plan.md)，当前能力见[编辑能力](../capabilities/coding-edits.md)，进度由STATUS管理。

后续第2项整体审阅已由用户明确延期，第4项多Agent编码集成已完成技术、真实体验与理解复核并收口，见[体验记录](2026-11-03-multi-agent-coding-experience.md)。自建撤销及“接受=已查看”已取消。表中stage/revert属于App产品对照，不是终端TUI已有的逐文件操作入口，也不构成本项目待补承诺；未来Git接入再考虑基于Git的工作区撤销。TUI协作能力支持委派与汇总，不等同自动解决写入冲突或保证组合正确。

核对日期：2026-11-02。本文帮助学习者确认008与Codex的差距。用户已选择现成apply_patch、单Call多文件和Turn累计差异，下面已按这一选择更新；具体方案见[008计划](coding-integration-plan.md)，实施门禁只看[STATUS](../STATUS.md)，四项延期条件看[DEFERRED](../DEFERRED.md)。“做完后”指完成相应实现与验收，不能当作当前已具备。

源码基线为本机 Codex `59cd242d5ea7464c8450b9f50a802ffdba0a7407`；相关源码无本地差异。CLI/core 的编辑和进程语义按此版本静态核对；App 的审阅和 worktree 产品能力按当日官方文档说明，不假设全部客户端都具备。未编译或运行上游测试，不评价模型修复正确率或宣称能力百分比。

## 编码主链与编辑操作

| 用户需要做什么 | Codex 对照范围 | 按当前008提案完成后 |
| --- | --- | --- |
| 读代码、定位、修改后继续检查和修正 | 模型使用工具持续推进，执行结果返回上下文 | 具备；复用既有循环并接入编辑，不另建编码状态机 |
| 修改已有文件 | apply_patch 的 Update，支持多个修改片段 | 纳入008，复用现成Update及匹配实现 |
| 新建文本文件 | Add；底层可写已存在目标，并可创建缺失父目录 | 纳入008，沿上游Add语义接受控I/O，不再预设create-only |
| 删除文件 | Delete；非递归文件删除 | Deferred第1项；008结束后讨论。当前Patch中含Delete须在副作用前拒绝；有效权限内命令仍可能完成 |
| 移动/重命名，并同时修改 | Update + Move to；并非原子重命名事务 | Deferred第1项；008结束后讨论。当前含Move须在副作用前拒绝 |
| 一次请求改多个文件 | 一个patch可含多个文件，顺序执行 | 已纳入008；单Call多文件，不承诺事务或自动回滚 |
| 上下文定位与空白差异 | 精确失败后依次尝试空白和部分Unicode归一，采用首个匹配位置 | 沿复用引擎，不再实现本地唯一精确替换算法 |
| 保留用户其他修改 | 局部操作结合模型的保留要求；不能泛化为整仓版本锁 | 基于当前内容局部替换；保证范围为匹配规则及受支持写入机制，不保证业务判断一定正确 |
| 部分失败 | ApplyPatchFailure携带已发生delta；不精确时标记exact=false；不自动回滚 | 复用并适配单Call内跨文件的实际delta/失败/精度事实，多Call仍分别保留结果 |

源码依据：[操作语法](../../../../codex/codex-rs/apply-patch/src/parser.rs)、[文件应用与失败delta](../../../../codex/codex-rs/apply-patch/src/lib.rs)、[多片段计算](../../../../codex/codex-rs/apply-patch/src/file_update.rs)、[匹配策略](../../../../codex/codex-rs/apply-patch/src/seek_sequence.rs)。重点位置：parser.rs:39/66，lib.rs:213/254/279/391/438/473/501/583/603/619/647/765，file_update.rs:25/60，seek_sequence.rs:12/35/41/54/77/97。

Codex的Add可覆盖是底层实现的操作语义，不代表用户任务授权任意覆盖。008沿复用语义接入权限和实际变化记录；已撤销原先create-only、唯一精确匹配及每Call单文件的提案，不在现行对照中保留为目标。

## 观察、执行和协作

| 能力 | Codex 对照范围 | 按当前008提案完成后 |
| --- | --- | --- |
| 单次编辑实际差异 | 应用层接收实际patch delta，不只保存模型意图 | 新增；Output及工具详情提供有界实际差异 |
| 当前Turn累计净差异 | TurnDiffTracker聚合已提交patch delta；不精确时使跟踪失效 | 已纳入008，复用算法；明确Turn作用域、精度失效、模型读取与UI展示 |
| 可交互的整体差异审阅 | App审阅面板可看仓库差异、行内反馈及按文件/片段stage或revert | Deferred第2项，008结束后讨论；本次单次及Turn差异不等于独立审阅产品 |
| 编译、测试、静态检查、格式化 | 命令工具执行，模型选择和解释 | 009已提供基础，008验证其与编辑串联；当前Windows非交互PowerShell，默认30秒/上限120秒 |
| 长命令、交互终端、续接输出和输入 | unified exec支持进程ID、yield、后续write_stdin及TTY路径 | Deferred第3项，008结束后讨论；本次仍受120秒及非交互边界限制 |
| 命令输出 | 有界输出，返回截断/遗漏、退出或仍运行等事实 | 复用009；stdout/stderr各最多2048字节，完整长日志需在权限内另存后读取 |
| 权限、沙箱和审批 | 权限配置与审批是独立机制，覆盖相应执行路径 | 009既有有效权限和MXC继续使用，008补宿主写入判定；审批继续后置，不对齐完整权限产品 |
| 子Agent参与编码 | 可委派并写入；共享工作区写入仍需协调，不能由Thread身份推出隔离 | 协作底座已有，子方已有可写命令；并行写入/组合验证闭环归Deferred第4项，008结束后讨论 |
| 独立工作副本 | App可管理Git worktree，在不同副本开展任务 | 不新增自动worktree、独立分支装配或集成流程 |
| Plan与进度管理 | 有Plan协作模式、提问机制，以及与Plan不同的update_plan进度工具 | 可通过对话讨论计划；不新增专用Plan模式、结构化进度工具或界面 |
| 专门代码审查 | CLI/IDE的review入口可选择未提交/分支/提交范围 | 模型仍可按普通任务阅读并评审；不新增专用review任务、范围选择或结果面板 |
| Git交付 | App worktree流程提供建分支、提交/推送/PR等产品入口 | 不新增自动提交/推送/PR；命令能否执行仍取决于权限、凭据和用户授权，默认元数据写保护不可忽略 |

进程源码：[请求中的TTY、等待及进程身份](../../../../codex/codex-rs/core/src/unified_exec/mod.rs)、[续接进程与结果](../../../../codex/codex-rs/core/src/unified_exec/process_manager.rs)、[命令输出](../../../../codex/codex-rs/core/src/tools/context.rs)。关键位置：mod.rs:110–138，process_manager.rs:879/895/1002/1075/1106，context.rs:380。本地边界见[受限命令能力](../capabilities/restricted-commands.md)。

差异源码：[TurnDiffTracker](../../../../codex/codex-rs/core/src/turn_diff_tracker.rs):47/92/97/108/184/236、[工具事件消费delta](../../../../codex/codex-rs/core/src/tools/events.rs):281/308。它不重读整个工作区，不能覆盖任意Shell、格式化器或外部编辑器的全部变化。模型报告、单次工具差异、Turn净差异和Git总diff各有不同来源，不能互相冒充。

Plan源码：[Plan模板](../../../../codex/codex-rs/collaboration-mode-templates/templates/plan.md)、[进度工具](../../../../codex/codex-rs/core/src/tools/handlers/plan.rs)、[提问处理器](../../../../codex/codex-rs/core/src/tools/handlers/request_user_input.rs)。Plan指令和模式分支不等于文件系统自动只读。

官方产品依据（当日查阅）：[CLI与专用review](https://learn.chatgpt.com/docs/codex/cli)、[审阅面板与stage/revert](https://learn.chatgpt.com/docs/code-review?surface=app)、[Git worktrees及交付流程](https://learn.chatgpt.com/docs/environments/git-worktrees)、[权限与审批](https://learn.chatgpt.com/docs/agent-approvals-security)、[Subagents与并行写入注意事项](https://learn.chatgpt.com/docs/agent-configuration/subagents)。这些产品入口不代表本机固定core版本的全部客户端体验。

## 不能默认当作Codex已有强保证

- 支持多文件补丁，不等于跨文件事务、全部成功或全部回滚；Move to也可能在写目标后删除源失败。
- 有历史、diff或App的revert按钮，不等于全工具、全文件、跨崩溃的自动副作用撤销。Git审阅面板还包含用户和其他来源的变化。
- 有局部上下文匹配，不等于跨进程文件版本锁，也不证明业务语义没有过时。
- 有测试工具和模型验证要求，不等于任意检查成功即可确定业务验收；本轮未发现可据以宣称通用“所有测试通过才允许回答”的强制门禁。
- 有子Agent和worktree，不等于每次spawn都自动获得独立工作副本；共享副本仍可能冲突。

## 对008范围选择的影响

四个M阶段覆盖008完整实施范围，不是Codex全部能力。用户已确定复用现成apply_patch、单Call多文件、Turn累计差异；删除/移动仍按四项Deferred登记，008后主动拉回讨论，不把接口选择自动解释为开放全部操作。

按方案完成后，可以提交多文件Add/Update补丁、查看单次及当前Turn累计净差异、运行检查并继续修正。删除/移动、整体审阅、长命令交互及多Agent编码集成仍保留明确差距；具体复议范围和触发只在STATUS维护。

现成apply-patch crate可复用但带上游exec-server耦合，TurnDiffTracker在core中为私有模块；本地按固定版本复用算法并接CBA受控I/O，不通过本机path依赖或引入整个Codex运行时来取得它们。复用是用户已选原则，后续固定的是接入方式，不重新讨论是否从零实现。

官方[Codex Prompting Guide](https://developers.openai.com/cookbook/examples/gpt-5/codex_prompting_guide)推荐其apply_patch格式并说明模型有相应训练。它支持接口选择，但不证明CBA所接全部模型都具有相同适配表现，仍需本地确定性与真实任务验收。
