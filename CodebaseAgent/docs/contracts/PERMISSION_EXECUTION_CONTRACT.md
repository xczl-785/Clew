# 权限与受限命令契约

本契约拥有宿主权限、三档审批与命令执行的已确认行为；当前工作与独立验证边界只看[STATUS](../STATUS.md)。仓库读取工具通过独立访问层消费同一有效权限，具体入口限制遵守[仓库契约](REPOSITORY_CONTRACT.md)。固定Codex来源、原阶段取舍与演进证据见[权限历史包](../archive/permissions/README.md)，原计划不覆盖本契约的现行语义。

Windows沿用用户确认的 Codex/MXC 实测边界：启动时不存在的 readonly 目标允许首次创建并写入；启动前已存在的目标受只读限制。权限层保留只读规则，后端不额外将缺失 readonly 转成 deny，不承诺首次创建保护。显式 deny 另行生效。对照与决定见[调查记录](../archive/2026-10-29-permission-migration-native-gap.md)。

## 权限来源与范围

- 资源基线由应用级宿主配置和绑定工作区生成。模型参数只提出具体申请，权限须经宿主决定，Skills、仓库文本和普通对话历史不能授权。权限模式属于Thread宿主元数据；新建根Thread的模式按空白页显式选择→本次进程的临时默认→全局`permissions.mode`取值，均缺失时采用ask；这些初值不覆盖已有Thread保存的档位。受限基线为workspace-write：广泛读取（Windows每次命令物化卷快照，Mac由Seatbelt路径规则表达），工作区与约定临时目录可写，元数据只读，网络默认禁止。
- 新建或重新打开会话重新计算宿主受限资源基线，但已有Thread的模式从其权限元数据恢复，不从全局默认或审批历史推断。`/permissions`保存该Thread的选择并更新同一父子会话组的版本化策略，不写全局配置；主动通过`/permissions`选档成功（含空白页）后更新独立的进程临时默认；已有Thread须先持久保存成功，失败时Thread模式与临时默认均不变。空白页不创建Thread，只在首条消息创建时保存所选档位。切换／恢复Thread、模型重建及子方装配只消费当前Thread／父方模式，不更新临时默认；`/new`、`new_thread`及删除当前对话后的新建均沿用临时默认，退出进程清空，不写全局配置。精确持久边界见[Thread权限模式](PERSISTENCE_CONTRACT.md#thread权限模式)。已批准动作不改写资源基线。子Agent继承父权限策略而不继承具体动作批准，cwd不产生授权。模式、reviewer或策略更新使旧待审请求／缓存失效，所有Worker动作包括免审和Full Access都须通过与更新串行化的最终启动门禁。每次受限进程启动重新生成卷/目录物化快照；这不构成运行中新目录拒读保证，当前原生MXC可读到后来新建的部分卷根直属目录，写与deny限制仍须兑现。
- 工作区普通路径与只读/deny 例外分别表达。更具体路径优先，同路径冲突 deny > write > read；无法被后端准确表达的规则拒绝启动，不能悄悄丢弃或扩大权限。
- 工作区根直属`.git/.agents/.codex/.aws`无论是否存在均生成默认只读规则；`.git`指针另保护实际gitdir，畸形指针仍拒绝。额外可写根与临时根按既有直属元数据生成，不无条件保护缺失名称；不递归保护普通嵌套同名目录。准确范围见[验证矩阵](../guides/permission-command-checklist.md#默认元数据保护矩阵)。受限基线还保护应用配置、凭据、历史和安装目录；普通基线不能以宽泛write覆盖。具体动作的显式批准和Full Access属于不同的资源配置，不宣称上述只读保护在无沙箱命令中仍有效。
- 已存在的配置别名在会话解析时绑定规范化目标；读取工具复验当前访问目标，但权限规则不自动追踪配置别名后来的重定向。配置快照与每次启动的后端物化是两件事，不承诺对抗运行中的路径替换。
- 有效权限同时供受限命令和四个仓库工具使用：前者由平台沙箱（Windows MXC / macOS Seatbelt）限制进程及子进程，后者由 RepositoryAccess 检查宿主读取。四工具仍限制在绑定仓库内，不因外部目录获授权而扩大能力；Skills 包等其他宿主访问仍归各自契约，不能概括为所有宿主 I/O 已被沙箱覆盖。
- deny 阻止目标内容读取，不等同隐藏存在性。Windows 原生验证中，父目录枚举仍能看到被拒绝目标的名称；四工具主动过滤拒绝条目，但保留聚合跳过计数。不得宣称命令与四工具的目录列表完全相同。

macOS使用固定来源Codex提取的Seatbelt后端，不依赖MXC。宿主对Mac大小写和Unicode组合形式的限制别名采用保守匹配，即使目标尚不存在也保护；该匹配只用于收紧read/deny，不通过折叠授予write。大小写敏感卷上的歧义规则也可能被明确拒绝。缺失readonly路径也受只读保护，宿主编辑工具采用同一边界；不将Windows首次创建例外推广到Mac。`include_temp=false`不自动增加Mac通用临时目录写权；系统兼容读取不能覆盖显式read/deny限制。deny限制文件内容访问，不额外承诺禁止执行已缓存系统程序或隐藏所有存在性信息。

## 工具入口

- `run_command`接收command、可选cwd、timeout（总执行秒数，默认30，上限86400）、yield_time_ms（单次观察毫秒数，1–30000）。不传yield维持原同步等待；传yield可先返回正在运行的命令身份。应用审批装配后，还提供`sandbox_permissions=default/use_additional/require_escalated`、`justification`及`additional_permissions={readwrite:[绝对路径],network:bool}`；require_escalated只适用于命令。授权层解释并剥离元数据，底层引擎不自行审批。不开放helper路径或环境覆盖；观察期限不是执行超时。
- `poll_command`、`stop_command`严格接收process_id、可选yield_time_ms（默认1000，同上边界）。身份由宿主生成并绑定Thread/Session，不是任意系统PID；错误归属、丢失或已驱逐身份明确拒绝。poll仅观察，stop请求停止并观察；取消poll不自动停止命令，stop已接纳后不因等待取消撤销。
- Windows 解释器由宿主选定绝对路径，命令作为独立 argv 参数传入非交互 PowerShell。宿主构造必要环境，不传播应用的模型凭据。不支持平台不冒充具有沙箱执行能力。
- Mac由宿主固定使用`/bin/sh -c`非交互执行，脚本作为单独argv，不拼入cwd；只传宿主白名单环境，不继承模型凭据、代理变量、shell启动钩子或SSH agent socket。受限路径使用固定`/usr/bin/sandbox-exec`，不搜索PATH替代沙箱程序；显式批准的无沙箱路径继续使用同一进程组监管。
- shell 准备层仅对权限层已解析并准许的 cwd 生成兼容表示；可安全简化时采用普通 Windows 路径，需要扩展路径语义时保留。不为兼容 shell 改写权限规范路径或扩大目录授权，也不全局裁剪路径前缀。
- 宿主先执行控制台 UTF-8 初始化，再解析用户脚本，使语法解析错误也使用初始化后的编码。用户文本作为编码数据进入 bootstrap，不直接拼入外层语法；末语句成功/失败状态先保存，待对象格式化输出排空后才退出，解析失败默认返回1。显式 exit 和终止错误保留各自退出行为，不自动改变 ErrorActionPreference。此默认值不保证任意外部程序的自有编码或脚本主动修改编码后的输出；不依据文本内容猜编码、重试命令或改动权限。
- 通过现有受管Worker执行并声明Exclusive，明确选择受限或无沙箱启动；两者共享命令身份、输出、超时、停止与回收。配置／参数／策略错误、后端不可用明确失败，不自动重试、扩权或回退。无沙箱请求须显式空文件系统限制、允许网络及显式环境，不能悄悄忽略遗留的deny／readonly字段。
- stdout/stderr持续排空且分别有界。同步路径保留原每流2048字节头部；续接每次每流最多2048字节，保留UTF-8未完成尾字节，提供绝对byte offset、当前观察末尾及丢弃区间，不重放旧输出。后端与宿主每流增量缓冲各限64KiB，溢出丢弃旧内容并报告gap。output_pending表示宿主尚有保留输出，退出后可继续取。回执缺失或持久化失败不保证重交已消费输出。非零退出不自动推断成权限不足。
- 输出适配层仅在截断标记为真时省略末尾不完整的 UTF-8 字符；真实非法字节及未截断的不完整数据仍按 lossy 转换显示。后端字节上限、原始捕获及截断标记不变。
- 结果适配层可增加 `diagnostic` 和启动错误的 `error.message` 解释结构化事实；它们不替代或重分类 `fact`、`rejection`、exit_code、stop_reason 与 resources_reclaimed。stderr 中出现“拒绝访问”等文本不能据此伪造沙箱拒绝事实；`rejection: null` 也不证明运行中没有操作被限制。退出 0 不单独证明业务目标达成或资源已回收。

## 审批与三档

- ask为人工决定，auto为独立模型决定，full_access采用Disabled资源配置与Never普通审批。Full Access取消文件系统沙箱限制并允许网络，命令策略禁令仍适用，不赋予宿主OS用户本来没有的权限，不扩大仓库读取和patch工具的根目录／文本能力。命令仍受监督，不因切档承诺撤销已接纳启动或已产生的副作用。
- 命令准入有Allow、NeedsApproval和Forbidden，并附有界政策原因。交付与验证状态见[STATUS](../STATUS.md)。Ask／Auto对无扩权、未识别危险的普通命令直接在原沙箱运行，不逐条人工／模型审批；已识别危险命令分别交人工／独立reviewer。Full Access对已识别危险返回Forbidden，不弹审批、不启动；任何Forbidden都先于Full快捷路径及批准缓存，不能被用户批准或reviewer覆盖。普通Allow只免命令审批，不免资源审批或沙箱。原五条字面免审已由普通fallback承接，不保留双引擎。
- 命令分析按实际PowerShell／POSIX shell识别有限危险规则及可识别的复合、管道、条件与包装片段，取更严格结果，仍执行原始完整脚本。未知程序和无法完整解析的脚本不一律转审批；保留完整调用与可支持的危险启发式，无已知危险或扩权要求则按当前资源边界执行。opaque不是安全证明，不承诺识别任意动态、编码或解释器内部程序。可识别wrapper递归超过8层时保守需审批／Full拒绝，回执原因明确为“analysis nesting limit”，不伪造已确认破坏性操作；这不同于普通未知程序／opaque fallback，也不提供完整解释器保证。不提供持久DSL／prefix规则、显式allow覆盖危险或凭allow绕沙箱。
- 命令退出非零、普通错误或沙箱拒绝均返回真实失败，不自动重试、自动扩权或解除沙箱；模型可以另提显式资源申请Call，仍按原审批和最终启动门禁执行。
- `apply_patch`的受限基线可写目标正常执行，声明只读目标保守申请具体hunk源／目标写权；启动前和实际访问仍复验，不自动授予整个父目录。网络search／URL open在基线禁网时申请本次网络；ref／find不联网，不因此审批。显式deny不能由单次受限grant移除；需保留deny的命令只按明确额外写根／网络构造受限请求，无法表达则拒绝。
- 请求绑定Thread／Session／Turn／Step／Call、完整原参数、模式／策略版本。收到决定不代表启动；取得Worker许可后最终版本核验与一次性授权消费定义Starting，和切档串行化。先切档则旧授权不能启动，先提交Starting则沿旧快照继续，停止走stop／取消。等待决定不持目标Worker的Exclusive；同批次后续冲突动作不能越过。
- 人工可以批准一次、批准当前Session的同一完整动作、拒绝或终止。会话缓存按工具／参数／权限及策略版本严格匹配，父子隔离；变化后重审，关闭或重开Session不恢复。普通聊天“继续”不产生批准，回复必须携带正确请求身份。拒绝可让模型继续其他方案，终止／取消停止本轮；迟到回复不得投给下一动作。
- auto捕获当前有效主profile创建独立reviewer，复用既有模型接入，调查只开放调用方可读上界内的四个仓库只读工具，无命令、写入、联网、协作或提权。政策指令与执行Agent分开，不能自批或从仓库正文推导用户授权；根外证据缺失如实表达。low／medium允许、high需充分授权与窄范围且无绝对禁止、critical拒绝，这些属于模型政策，宿主只接受合法结构化outcome／risk／authorization／rationale，不从文字猜测批准。
- 审查采用90秒总预算，临时请求故障最多重试两次，正常deny／解析失败不重试；预算覆盖全部只读调查与重试。timeout、取消、协议／会话失败分别返回，失败不等于危险结论。仅完整输入超过审查预算允许转人工；其他失败不放行、不自动转人工。真实Provider可用性与判断质量不能由离线测试推断。
- TUI将人工请求汇入有界队列并显示身份，人工审批Esc只取消／终止对应请求；Auto不弹层，当前会话匹配工具显示审查中，不能由人工随意点击批准。Auto非模态时Esc沿普通界面取消当前Turn，子方保持自身独立取消入口；输入预算超限转Ask仍进入人工队列。切档显示当前Thread的实际模式，Full Access明确确认；根Thread模式先完成独立权限元数据保存再发布切换，失败拒绝该次切换并保持原mode／version。父子共享根Thread的broker／持久owner，子恢复继承父当时模式，不覆盖根owner。进程临时默认由主动选档成功更新，切换／恢复不更新；全局初值通过`/settings`中的“新对话默认权限”保存到`permissions.mode`，仅修改全局初值，不更新进程临时默认、空白页显式选择或已有Thread模式；保存成功后反馈，失败不发布新值；选择Full须独立确认，不把picker自动保存全局；文件resume同样使用Thread保存的档位。
- 最终Output可附可选、独立有界审批receipt：来源、版本、决定、是否接纳启动及有限审查／政策理由。策略允许不冒充用户批准；宿主策略禁止使用`policy_deny`来源、决定为空、`start_admitted=false`及有界rationale，不伪造人工／模型审查决定。工具仍可用既有审批拒绝错误携带Forbidden原因及独立receipt，不将它冒充进程已启动后的失败。正文／退出事实不被替代；receipt是审计事实，不是可执行授权。恢复Thread模式不恢复具体动作批准；请求、动作或批准缓存均不重放，审查用量与主执行用量分别判断。缺少有效权限旁路元数据的旧根Thread不能恢复为可执行会话，不补造旧模式；JSONL schema及只读历史解析不因本次改变。

## 生命周期与历史

- Call 持久化成功后才能执行；每个 Call 只有一个 Output，继续使用现有取消、持久化和迟到结果规则。
- 结果附带`reclamation_scope`：Windows为`job_tree`，Mac为`process_group`。`resources_reclaimed`只确认该命名范围。Mac必须直接child已reap、原进程组不存在、两路输出reader退出才为true；发送TERM/KILL或root退出都不单独成立。Mac先观察退出并保留leader PID，原组无其他成员后才回收并永久停止使用该组编号；组信号被拒绝时保留未确认状态，不转为逐个成员PID发送。主动脱离原组的后代仍继承Seatbelt但可能存活，宿主hard-exit自动清理未承诺。脱组后代持管道时继续报告未确认并保留占用，不能伪造完成。
- 进程结果与资源回收分开。续接state区分running/stopping/exited，调用Output已提交不代表进程结束。原ManagedWorker持有实际Execution与Exclusive直到真实回收并退出；poll/stop走Coordination。运行期间其他仓库Worker仍被拒绝；回收结果到supervisor确认worker退出有短暂窗口，准入继续以执行域为准。无法确认启动或清理时保留占位/quarantine。
- 同一Session内可跨Turn续接。原启动Turn取消可停止命令；后来Turn取消poll仅停止观察。丢弃最后命令宿主（如Session替换）请求停止；应用退出请求全部工具停止并最多等待5秒，未确认写入诊断。句柄不跨应用重启恢复。
- 最多保留32个命令身份，优先驱逐已结束且输出已取完的记录；未读终态不自动驱逐，满额明确拒绝新启动。新Call结果不替换旧running Output，恢复不重放启动。
- 部分成功后的越界失败或取消不回滚已完成写入；恢复不自动重放旧命令。只恢复专门保存的Thread模式，不从普通历史、旧审批receipt或工具结果恢复具体动作权限。
- 无PTY、跨应用持久后台会话、追加输入、持久授权规则或跨重启审批恢复。stdin和PTY沿后续方案安排，不因续接或通用审批宣称支持。

固定版本依据与原方案差异见[历史提案](../archive/2026-10-29-permission-execution-proposal.md)，复测方法见[操作清单](../guides/permission-command-checklist.md)，已结束实践的证据与边界见[收口回顾](../archive/2026-11-02-permission-practice-closure.md)。
