# 2026-11-06 三级权限与审批技术交付

历史说明：分批交付证据，保留当时测试、限制与安装指纹；其中“待体验/尚未验收”是对应交付时点，不是当前待办。后续用户体验通过与未覆盖范围见[收口记录](../closed/2026-11-06-permission-approval-ui.md)。本次文档整理未重跑这些代码测试。

本文是本轮实现、验证和安装的固定快照，不决定后续工作或用户验收。当前状态见[STATUS](../../STATUS.md)，现行语义见[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，操作见[权限指南](../../guides/permission-approval.md)。本轮未调用真实模型，未将离线测试或安装成功记为用户体验／理解复核通过。

## 实施与职责

用户确认[渐进计划](permission-approval-plan.md)后连续实施P0–P5技术范围。主方负责批次授权等待、实际启动门禁、SessionFactory／父子包装器、真实接线和集成；三个subagent分别承担审批域／独立reviewer／持久receipt、平台无沙箱执行／动作资源视图、TUI／三语与操作指南。各包连续集成后统一构建安装，没有将内部阶段变为等待用户回复的关卡。

- 公共准入在持久Call之后、实际Worker之前等待，不占目标Exclusive。所有Worker动作含Allow／Full Access都通过版本化的一次性启动门禁；同批次顺序、取消和唯一Output保留。
- 宿主资源基线与动作权限视图分开；命令、patch、联网使用原受监督执行域，授权视图复用原差异跟踪、命令身份和网页缓存。
- Full Access真实使用无沙箱启动，Windows仍使用原Job树owner，Mac仍使用原进程组owner；不是沙箱失败回退。原生请求拒绝残留的文件系统／禁网限制，不能悄悄忽略。
- 父子共享策略broker但Session缓存独立；父模型重建保留同父组broker并更新reviewer，基线变化关闭旧组。父TUI与子Tools各自关闭审批Session，历史不恢复授权。
- 自动reviewer使用独立Model／Agent、四个只读仓库工具、90秒预算和有限临时请求重试。结构化决定、审查失败及仅输入超限的人工回退分别表达。
- receipt独立于工具正文，记录来源、版本、决定、Starting事实及有限理由；普通和Skills输出、History／TUI恢复兼容，不挤占原命令JSON正文或制造可重放授权。

## 两次轻量复核及修正

P2复核发现`prepare_in_context`的patch直接准备入口可绕过审批装配检查，已补守卫并验证普通可写／只读目标都不变化。等待与最终门禁、无沙箱监管、父子broker和Session关闭作定向核对，不进行无关全仓重构。

P4复核发现缓存满时授权从ApprovedForSession降为Approved，但Worker可能提前冻结旧receipt。现改为commit_start成功后取最终receipt，同时用于managed publisher及普通结果；第65项会话批准回归证明实际仅批准一次时不再持久成会话授权。审查risk阈值属于模型政策，宿主按结构化outcome执行；不将policy文本存在夸大成宿主确定性风险判断或真实模型质量保证。

## 验证证据

| 检查 | 结果与范围 |
| --- | --- |
| `cargo test --locked --lib` | 首轮443通过；后续修改的审批／工具域分别再验证23和28通过，不将重叠测试累加成独立覆盖数量 |
| `cargo test --locked --bin codebase-agent -- --quiet` | 最终647通过、19项既有条件测试忽略；含12项审批UI、三语、模式默认保存、父子模式更新及原交互回归 |
| `tests/approval_admission.rs` | 5项普通测试通过：等待零Worker、取消与迟到、readonly patch批准及Session隔离、第65项回执、真实Full Access根外写入及监管 |
| `tests/parallel_tool_scheduling.rs`、`command_skill_continuation.rs`、`permission_boundaries.rs` | 分别11、2、4通过，permission boundaries另2项条件忽略；验证批次顺序、取消、共享域和原路径约束 |
| `tests/run_command.rs` | 3项普通测试通过；7项原生条件测试不自动运行。旧“不支持审批”文案断言按现行含义更新，缺helper仍明确失败且不回退 |
| `tests/web_retrieval.rs`、`world_state_lifecycle.rs`、`subagent_lifecycle.rs` | 分别3、4、4项通过；另新增network deny等待批准前零service调用的定向测试通过。真实匿名服务2项未自动调用 |
| Windows底层native | `restricted-execution-mxc --lib` 24项通过，应用`restricted_execution::`16项通过，覆盖argv／Unicode／显式环境、无helper启动、timeout、Job后代取消、长命令续接与stop |
| 安装后MXC链路 | 用新安装helper显式运行`native_approved_grant_preserves_denied_read_and_partial_side_effects`和`native_command_loop_enforces_paths_and_preserves_partial_effects`均通过；批准写入指定临时目录仍拒读deny文件，部分写入不回滚 |
| 静态与文档 | `cargo check --locked`、`cargo fmt --all -- --check`、差异检查及相关本地链接检查通过 |

定向测试只使用隔离临时夹具／脚本模型／本地假服务，没有读取真实密钥或调用真实模型。原生MXC测试通过显式`MXC_TEST_HELPER`选择本轮安装helper；不把未执行的7项原生组合、所有网站／模型或跨平台场景宣称已覆盖。

## 与固定Codex的实际对应

参考为`D:\Program\codex`的`013972416711fafcc05fee618d42d22d1a4e3c7c`。课程0012／0038与当前源码交叉核对，原始路径见渐进计划。CBA独立实现，不依赖本机Codex代码路径。

| 范围 | 本次实现与差异 |
| --- | --- |
| Ask／Auto／Full Access | 三档及真实资源／审批者区别已接；Full Access不再宣称保留旧profile的文件系统限制 |
| ExecPolicy | 保留准入三种语义；首版仅完整字面少量只读命令默认Allow，其他完整命令保守审批。比Codex完整shell分析／规则体系更窄，普通构建命令可能多一次审批；不冒充完整ExecPolicy兼容 |
| 人工／模型结果 | 单次、Session批准、拒绝、终止、timeout和审查失败分别处理；仅输入预算超限可转人工 |
| 模型与调查 | 默认复用当前主profile，独立审查上下文；只装四只读工具，无命令／联网／协作／提权。未复制Codex模型名称或全部reviewer工具；风险阈值是模型指令，不是第二套宿主风险引擎 |
| 资源与工具 | 保留受限基线的可配置network及路径例外；根外写命令可按明确批准执行，受控读取／patch仍限仓库，路径补全保持受限基线范围 |
| 会话与审计 | 严格缓存摘要键、最多64项，父子／Session隔离，更新失效；cache满后新增批准只供本次。receipt和最近失败证据有界，恢复只显示事实，不恢复授权 |
| 外围体系 | Read Only产品模式、自定义profile平台、持久规则DSL／prefix、独立request_permissions平台、异步Guardian／预热、hooks／组织策略、网络域名代理、MCP／Skills专属审批等继续按Deferred处理 |

## 安装指纹及保留验证边界

使用`scripts/dev-install.ps1 -NoPathUpdate`成功构建安装debug主程序及helper，未修改PATH。构建产物与安装文件SHA-256分别一致：

- `codebase-agent.exe`：`7A7D41564B7348070DEC22C3EA1401C59BB34160442352DE4BC0ABE07B4F9CCB`。
- `mxc/0.1.0/mxc-helper.exe`：`A6D5441CF986F9E1EA30A9E272474489C757A65C57EC71AE77E6F4B33912CC39`。

Mac新增无沙箱启动仅静态核对／rustfmt解析，本机没有Mac target或原生执行环境；不把Windows测试或Mac crate在Windows的零测试当作Mac证据。真实模型审查的接入质量／成本、用户实际TUI体验与机制理解仍待集中复核；reviewer用量保留在其进程内有界report，不纳入主`/usage`或跨重启持久累计。之前已收口主题及独立待验收项不被本轮代为关闭。

## Thread权限归属修正

用户明确将产品行为收敛为两层：全局配置仅决定新对话初值，当前对话的模式独立保存，恢复、重新打开与模型切换保持该模式。命令只修改当前对话；空白选择只供待开始的这一个对话，不写全局。旧对话不迁移。当时同进程的新对话运行默认及全局设置入口分别延期；前者随后已获授权并转入[现行权限来源](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)，后者随后由[全局权限初值设置交付](../2026-11-09-deferred-review.md#全局权限初值设置)承接。

实现沿既有broker控制面：`ThreadPermissionStore`持有独立`.permissions.json`，避免活动Turn期间与Agent争写JSONL；策略锁内先原子保存，成功后更新mode／version并失效旧请求和cache，失败维持原档。创建与重开显式分源，文件resume同步接线，子方保留共享父策略、根持久owner不被重绑。删除Thread同步清理元数据。

先红测试分别复现空白选择写全局、保存后重开仍读全局，以及setter未持久化；修正后库450项、应用654项通过，19项既有条件忽略。两处历史投影测试的三份新建Thread夹具显式初始化权限元数据，生产路径没有旧对话默认回退。`cargo fmt --all -- --check`、差异及文档链接检查通过；未调用真实模型，仍待用户TUI体验。

本轮使用`scripts/dev-install.ps1 -NoPathUpdate`完成debug构建与本地替换。主程序构建／安装SHA-256一致：`E6D3DDACFD99E49412ECECAB81AFA2285A5286766F78F5791253051AE449DBDE`。用户已退出旧进程后完成替换；未修改helper实现，未更改PATH。

## 进程临时默认交付

在Thread权限独立保存的基础上，用户明确临时默认通过`/permissions`更新。实现只新增宿主运行期状态：TuiPreferences持有共享内存中的可选模式，主动选择成功后更新；当前Thread仍先持久保存，失败不更新临时。空白显式初值优先，随后进程临时，最后全局配置；既有统一首问创建入口消费初值，Saved恢复路径继续忽略该初值，子方仍继承父broker。切换／恢复／模型重建不改变临时默认，退出进程自然清空；不写全局配置、不修改命令放行规则。

三项定向红测试先复现临时值为None而不是FullAccess；接线后应用658项通过、19项条件忽略，三语资源7项通过，格式／差异检查通过。回归包含空白后续新建、恢复Ask不污染临时Full、提交失败与新建／删除视图清理仍保留、fresh preferences清空、持久保存失败不改临时，以及真实SessionFactory的Create应用Full但Saved保持Ask和原sidecar字节。未调用真实模型，用户TUI体验仍待确认。

本切片由`scripts/dev-install.ps1 -NoPathUpdate`完成debug构建替换，构建／安装主程序SHA-256一致：`B6DB5045F53751AA38C8C1DF7AE346D3B554AE19B1DEA3576480C0CF8BB1B190`。未改PATH或helper实现。
