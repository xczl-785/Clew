# 命令执行策略的行为与渐进计划

历史说明：历史实施计划，阶段已结束，不再拥有推进入口。现行规则见[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)和[界面契约](../../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)，体验验收及独立保留项见[收口记录](../closed/2026-11-06-permission-approval-ui.md)。下文“当前/本轮/待实施”均为原规划时点；初版最小命令策略及默认保存假设已由后续计划/交付替代。

本计划拥有本轮命令策略的已确认范围、Codex裁剪、职责映射与实施顺序。用户已批准本计划并授权按既定节奏连续实施；当前动作与门禁只看[STATUS](../../STATUS.md)。已确认语义归[权限执行契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，实施证据归[交付记录](2026-11-06-command-execution-policy-delivery.md)，当前验证限制与验收状态看STATUS，不从阶段表重启已完成切片。

## 目标与证据边界

以Codex为主要参照，让正常编码所需的普通命令在宿主沙箱内直接执行，把前置审批集中到已识别危险操作与资源扩权请求；继续保留现有三档、动作授权、取消、执行监管和持久事实。此目标比“扩几条只读白名单”更大，但不需要重做沙箱或审批系统。

CBA基线`ffb39f1a85249d8b66778177dd0984872ef5c7db`；本地Codex固定干净提交`013972416711fafcc05fee618d42d22d1a4e3c7c`。规划阶段依据源码和既有测试静态核对，未构建／运行参考仓测试，也未执行CBA行为测试或调用真实模型；后续本轮实施验证另由STATUS和交付记录承接。Codex为本地学习分支，不将其SHA冒作官方发行版；跨仓链接依赖两仓同处`D:\Program`的布局，不产生源码／构建依赖。

### 实施前基线事实与真正缺口

| 主题 | 当前事实及证据 | 对本轮的含义 |
| --- | --- | --- |
| 命令准入 | [tools/approval.rs](../../../src/tools/approval.rs) L79、162–180：五条整串字面免审，其余折叠为`needs_approval` | 已有策略雏形，缺完整可解释的命令决策；不能说整个权限层缺失 |
| 模式与缓存 | [approvals.rs](../../../src/approvals.rs) L473–534：先FullAccess／无需审批，再查会话缓存 | 单纯把Forbidden标为“需要审批”会被快捷路径绕过，必须明确承接禁止结果 |
| 动作与资源 | [tools/approval.rs](../../../src/tools/approval.rs) L244–322：捕获模式／版本，保留原Action，按批准构造局部资源视图 | 复用请求元数据和资源授权；普通免审不能暗中扩大权限 |
| 启动门禁 | [tools/execution.rs](../../../src/tools/execution.rs) L410、554；[approvals.rs](../../../src/approvals.rs) L683：参数身份核对及最终`commit_start` | 复用一次性授权、模式版本、取消与启动串行化，不新建第二套门禁 |
| Worker与进程 | [agent/tool_batch.rs](../../../src/agent/tool_batch.rs) L111–138；[run_command.rs](../../../src/tools/run_command.rs) L173–226 | 审批等待不占目标Worker；执行继续携带文件／网络策略并受监管 |
| Codex主干 | [exec_policy.rs](../../../../../codex/codex-rs/core/src/exec_policy.rs) L777–922 | OnRequest对未命中规则、非已知危险、无扩权的命令通常Allow；未知程序不因不在清单中就审批 |

“普通命令”不是证明只读或安全后的分类。它是执行规则和有限危险检查没有要求前置处理、也没有申请扩权后的默认路径。沙箱限制资源影响范围，不保证工作区内所有修改都正确。

## 已确认行为基线

### 三个互相独立的决定

1. **命令判定**：是否普通执行、需要审批或禁止，附有界原因。
2. **审批主体**：需要审批时，Ask交用户，Auto交独立reviewer；Full Access对应Never，不转为隐式人工询问。
3. **执行资源**：原受限基线、本次获准扩权，或用户明确选择的Full Access。命令Allow只免命令审批，不关闭沙箱。

命令策略Forbidden与文件规则deny是不同维度。Full Access仍取消原文件沙箱限制，但不因此取消命令策略的禁止结果。

| 输入／结果 | Ask | Auto | Full Access |
| --- | --- | --- | --- |
| 普通命令，无扩权 | 直接在原沙箱运行 | 直接在原沙箱运行，不逐条调用reviewer | 在既有Full资源配置运行 |
| 已识别危险命令，无本轮未提供的显式规则覆盖 | 人工审批；批准后仍按该动作资源执行 | 独立模型审批；不是自动判定为批准 | Forbidden，不弹审批、不启动 |
| 普通命令同时申请额外写根／联网／相应升级 | 沿既有资源审批 | 沿既有模型审批 | 已具备的权限不重复申请，非法／不可落实请求仍失败 |
| 明确Forbidden | 不得被会话缓存或批准覆盖 | 不得被reviewer覆盖 | 不得被Full快捷路径覆盖 |
| 命令退出非零 | 返回真实错误 | 同左 | 同左 |
| 沙箱拒绝 | 返回真实失败；模型可另提显式扩权Call | 同左 | 不把普通失败解释成自动扩权理由 |

Full对已知危险命令拒绝是相对CBA现状的显式变化，应与普通沙箱直跑一并验收。Codex的Never是审批策略，不等于Full资源；这里对齐的是现有Full＋Never预设组合，不新增产品档位。

### 分析范围与无法识别时的行为

- 按实际宿主shell分析：Windows PowerShell、macOS `/bin/sh`，不把另一平台的语法当等价字面串。
- 首轮覆盖固定Codex危险规则的主体：POSIX强制rm、Windows强制删除及外部打开URL等；核对命令名、参数、常见别名／路径形式、可识别包装器及复合脚本中的字面片段。规则清单与反例在P2收敛，不扩成通用副作用推断或由模型给命令打安全标签。
- `安全片段 ; 危险片段`、管道、条件串联和嵌套包装不能只看第一段。识别到的片段取更严格结果；保留原始完整脚本作为实际执行对象，不重组出另一条命令。
- **未知可执行程序可以走普通路径；无法完整解析的脚本也不一律变成审批。** 对齐Codex：保留完整shell调用，继续做能够支持的危险启发式；无已知危险或扩权要求则按当前资源边界执行。不把opaque宣称为安全，不用其开头前缀授予整条脚本权限。
- 可识别wrapper递归超过8层时，固定Codex的`dangerous_command_match_with_depth`以`Other`返回，CBA沿用保守需审批／Full拒绝并以“analysis nesting limit”说明原因，不伪造已确认破坏性操作；此边界不同于普通未知程序／opaque fallback，也不提供完整解释器保证。
- 不实现完整shell解释器，不承诺识别任意动态生成／编码隐藏／解释器内部程序的危险语义。该限制与沙箱直跑的设计一并说明；不能以“全部动态脚本都已审查”验收。
- 保留现有非法参数、命令长度、cwd、环境和资源验证。真实后端不可用时保持原失败方式，不以普通执行替代沙箱。

Codex证据：[危险入口](../../../../../codex/codex-rs/shell-command/src/command_safety/is_dangerous_command.rs) L50–79；[Windows危险规则](../../../../../codex/codex-rs/shell-command/src/command_safety/windows_dangerous_commands.rs)；[Bash语法](../../../../../codex/codex-rs/shell-command/src/bash.rs) L24–97；[PowerShell降低](../../../../../codex/codex-rs/shell-command/src/command_safety/powershell_tree_sitter.rs) L4–14、143–168；[规则决策](../../../../../codex/codex-rs/execpolicy/src/policy.rs) L305–331、402–405。

### 失败与竞争路径

普通非零退出、stderr包含“拒绝访问”等文字，都不自动升级为结构化沙箱拒绝。对齐OnRequest主路径：沙箱拒绝后先返回原失败，由模型决定是否另提扩权；不做通用失败自动重试或自动解除沙箱。[Codex orchestrator](../../../../../codex/codex-rs/core/src/tools/orchestrator.rs) L394–472及[sandboxing](../../../../../codex/codex-rs/core/src/tools/sandboxing.rs) L345–350还含其他策略和受管网络分支，本次不复制这些外围路径。

命令判定、资源分析与原始动作绑定同一模式／策略版本。准备期间切档，旧判定不能获得新模式下可启动的授权；批准后尚未Starting时切档，由原版本核对和`commit_start`拒绝旧令牌。先Starting再切档，原进程沿已接纳快照运行，停止仍走取消／stop，不伪称撤回已有副作用。

## 对照Codex：做与不做

| Codex内容 | 本次取舍 | 原因／影响 |
| --- | --- | --- |
| 普通命令OnRequest式沙箱直跑 | **做**，同时适用于Ask／Auto的普通路径 | 这是本轮主要行为目标；Ask／Auto只区别需审批动作由谁决定 |
| Allow／NeedsApproval／Forbidden与有界原因 | **做** | 取代只有bool的命令决策，禁止结果不可被Full／cache绕过 |
| 有限危险命令、实际shell与可识别复合／包装形式 | **做主干** | 不能先全面放开再补危险检查；不承诺任意动态程序分析 |
| 解析失败回退完整shell调用及启发式 | **做** | 避免重新退回“不了解就普遍审批”；不把前缀匹配当完整证明 |
| 显式扩权先审批、批准不等于无沙箱 | **复用并核对** | 已有本次授权与资源执行链，不重做执行后端 |
| OnRequest失败反馈、模型另提扩权 | **保留／核对** | 不把失败重试和权限升级混合成自动补救 |
| Full＋Never下已知危险fallback拒绝 | **做** | Full是资源配置，不是所有策略都失效 |
| 命令显式allow／prompt／forbidden规则文件、完整DSL、持久prefix批准与编辑器 | **不做，继续Deferred** | 新增长期授权owner、更新撤销与信任边界，超出本轮主干；不是偷偷删去Codex事实 |
| 显式allow覆盖危险fallback、所有片段显式allow后绕过沙箱 | **不做** | 本轮没有用户规则平台；任何普通Allow都不产生资源扩权或沙箱旁路 |
| UnlessTrusted／Granular等完整策略矩阵及Read Only／自定义profile产品入口 | **不做** | 保留已有三档，不引入第二套用户配置空间 |
| managed-network域名代理审批、Hooks／组织策略、远程环境规则分发 | **不做** | 继续按各自Deferred场景启动，不扩命令策略为宿主管理平台 |
| 完整语言解释器、任意别名／脚本／程序语义证明、Linux新执行后端 | **不做** | 维护现有Windows／macOS范围；常见语法分析不等于完整解释器 |

Codex的危险检查实际位于**未匹配显式规则时的fallback**，显式Allow可能覆盖危险启发式；同一组匹配规则取Forbidden＞Prompt＞Allow。CBA首轮不提供该显式覆盖能力，因此已知危险在Full下仍拒绝。这是已标明的裁剪，不声称规则系统完全兼容。

## 架构映射与现有逻辑处置

采用现有“工具动作准备→审批领域→受监督Worker→平台执行”的结构。命令策略用静态类型、纯函数和按shell分开的分析实现；不建设动态注册器、回调规则平台或另一套Agent／审批编排。

| 所有者 | 本轮职责 | 不增加的职责 |
| --- | --- | --- |
| 建议新增`tools/command_policy`纯模块 | 接收实际shell类型、原始脚本及必要上下文，产出三态结论和有限原因；可按POSIX／PowerShell分文件 | 不调用模型、启动进程、访问配置owner或保有授权缓存 |
| `tools/approval` | 校验请求、合并命令与资源需求，捕获版本并保持原Action，构造局部执行视图 | 不用命令Allow改写文件／网络边界，不复制broker状态 |
| `approvals` | 拥有类型化准入结果的消费契约；Forbidden早于Full/cache，NeedsApproval复用User／Auto与取消；维持最终版本门禁 | 不反向依赖ToolRegistry、shell parser或具体进程后端 |
| `run_command`／`restricted_execution` | 保留真实shell、cwd／环境、资源请求及受监管启动；提供已有事实 | 不因策略Allow跳到无沙箱，不根据任意stderr猜测审批需求 |
| TUI／receipt／World State | 展示政策允许／需审批／禁止及原因；更新Full说明和模型可见行为说明 | 不自己判定命令安全，不把政策允许伪造为用户批准 |
| SessionFactory／父子／持久化 | 复用三档、独立Thread模式与进程临时默认、父子继承和原Call／Output | 不新增规则持久owner，不从旧receipt恢复授权 |

准入使用审批领域的`AdmissionDecision`三态类型，工具侧合并命令与资源需求；非命令资源bool可直接映射，无另一套旧API。宿主准备的策略版本保存在原Action，broker锁内在决策前校验，失配返回Stale，不伪造PolicyDeny。解析结果不能变成另一份执行脚本。版本核对沿用现有捕获、authorize后校验及`commit_start`，不因本轮增加可热更新规则配置；将来规则确需运行时更新时才纳入同一版本失效机制。

现有五条字面判断在P1先原样承接，保持中间阶段可运行；P3采用普通fallback后删除其特殊白名单职责，由新策略承接允许行为，不长期保留双引擎。审批缓存、动作绑定、Worker、进程监管、读写／网络边界均继续承载现有能力，不能随旧白名单一起删除。

解析实现采用经版本／许可证核验并锁定的tree-sitter及PowerShell／Bash grammar，不自制完整解释器；依赖与适配证据见交付记录。不引入Codex源码路径依赖或复制整个workspace。

## 渐进阶段与工作节奏

一个专题、一份总计划，三个工作包：A为P1公共准入，B为P2–P3行为接通，C为P4闭环交付。**P2的危险主干核对通过前，不交付全面普通命令免审。**

| 阶段 | 做成什么 | 验证／退出条件 | 交付节奏 |
| --- | --- | --- | --- |
| P0：本轮集中对齐 | 确认上文主流程、裁剪和Full／opaque两个重要边界 | 用户集中确认完整方案；源码与已知事实清楚区分 | 用户已确认授权，不重复设确认关卡 |
| P1：明确命令准入 | 纯策略owner与三态接线，现有字面行为暂保留；拒绝早于Full/cache，原因走原错误／receipt | 正常Allow仍受原资源约束；Forbidden在三档及cache命中时都不启动、不占目标Worker；其余工具审批不变 | 可提交基础切片，暂不宣称Codex式默认已交付 |
| P2：shell与危险规则 | Windows PowerShell、POSIX主体规则及常见复合／包装分析，原文执行与未知fallback语义固定 | 强制删除等正例；仅打印危险文本等反例；安全前缀后接危险片段、变量／嵌套及未知程序用例；跨平台纯逻辑测试 | P1＋P2后一次轻量对抗复核，阻塞行为问题立即修正 |
| P3：普通沙箱直跑 | Ask／Auto普通命令直接执行，危险和扩权分别走正确路径；Full危险拒绝；移除旧白名单职责 | 真实临时工作区中的读取、写入、构建型fixture不先审批；资源越界仍被后端限制；危险／扩权进入应有分支；普通报错不扩权 | 形成可试用增量，构建安装并按已有Git安排交付 |
| P4：完整闭环 | 父子、缓存、取消、切档、迟到响应、poll／stop、receipt与三语说明一致；集中核对Codex做／不做 | 正常／失败／竞争矩阵完成；必要回归和格式检查通过；原生平台与真实模型未验部分明确记录；学习者可解释一次完整链路 | P3＋P4后第二次轻量复核、最终技术交付；用户体验与理解单独验收 |

主Agent拥有行为矩阵、公共准入类型、broker／工具接线、最终集成及状态。按独立边界使用1–2个subagent：接口稳定后可并行处理平台分析器／测试，另一个处理说明与定向复核；公共`approvals`、`tools/approval`和最终门禁由单一负责人串行修改。阶段不再拆成反复等待确认的小关卡；新证据改变目标、行为或资源边界时再集中讨论。

验证沿现有Rust入口，聚焦策略单元、真实broker／tool batch、真实受限临时进程fixture；不调用真实模型来证明核心正确性。普通读写／构建fixture只操作测试临时目录，危险规则样本不得真的执行危险动作。Windows验证不能冒充macOS原生验证：POSIX策略可跨平台测试，Mac原生TUI／沙箱验证条件不足时单列，不重复建设平台后端。采用新解析依赖时运行其引入所要求的必要检查，不因纯文档规划运行Cargo。

## 集中验收样本

| 场景 | 必须看见的结果 |
| --- | --- |
| Ask／Auto执行普通读取、工作区写入与构建型fixture | 无人工／reviewer前置等待，仍有实际沙箱与最终启动门禁 |
| 同一普通命令同时请求额外写根／network | 命令Allow不免除资源审批，批准范围仅限原Action |
| 已知危险命令、或复合命令中的危险片段 | Ask进人工、Auto进模型；Full返回政策禁止且`start_admitted=false` |
| 输出一段看似危险的文本、普通未知程序、无法完整解析的脚本 | 不仅因字符串包含单词或程序不在名单就判危险；按已定义字面／启发式边界与fallback处理 |
| 策略拒绝且存在旧批准／cache | 不能启动，不把拒绝伪造成人工决定，不消耗实际命令Worker |
| 普通编译错误、程序退出1、stderr出现拒绝访问 | 返回真实错误，不自动扩权或重跑，不虚构SandboxDenied |
| 获准后尚未启动时切档／取消，或迟到批准 | 原版本／取消门禁拒绝；每Call一个真实Output，父子不串用批准 |
| 进程已启动后切档、poll或stop | 不重解释为未执行；沿原监管和回收事实处理 |

本计划已获批准，新语义写入唯一契约并从P1开始实施；实施进度由STATUS承接，P2危险主干复核通过后才接P3普通命令默认路径，完成后同步能力与证据。既有[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#三级权限审批的范围外增强)继续拥有范围外平台。实施授权不等于用户已验收新行为。
