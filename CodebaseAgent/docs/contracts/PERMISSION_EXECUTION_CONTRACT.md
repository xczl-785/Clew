# 权限与受限命令契约

本契约拥有实践 0009 已确认的目标行为；实施进度与验证缺口只看 [STATUS](../STATUS.md)。仓库读取工具通过独立访问层消费同一有效权限，具体入口限制遵守 [仓库契约](REPOSITORY_CONTRACT.md)。

Windows沿用用户确认的 Codex/MXC 实测边界：启动时不存在的 readonly 目标允许首次创建并写入；启动前已存在的目标受只读限制。权限层保留只读规则，后端不额外将缺失 readonly 转成 deny，不承诺首次创建保护。显式 deny 另行生效。对照与决定见[调查记录](../archive/2026-10-29-permission-migration-native-gap.md)。

## 权限来源与范围

- 权限由应用级宿主配置和绑定工作区生成，模型参数、Skills、仓库文本和 History 不能授予权限。默认采用参考 Codex 的 workspace-write：广泛读取（Windows每次命令物化卷快照，Mac由Seatbelt路径规则表达），工作区与约定临时目录可写，元数据只读，网络默认禁止。
- 会话固定有效权限配置；新建或重新打开会话重新计算，子 Agent 继承父权限上界。cwd 只选择工作目录，不产生额外授权。每次进程启动重新生成卷/目录物化快照；物化集合不构成运行中新目录拒读保证，当前原生 MXC 可读到后来新建的部分卷根直属目录，写与 deny 限制仍必须兑现。
- 工作区普通路径与只读/deny 例外分别表达。更具体路径优先，同路径冲突 deny > write > read；无法被后端准确表达的规则拒绝启动，不能悄悄丢弃或扩大权限。
- 工作区根直属 `.git/.agents/.codex/.aws` 无论是否存在均生成默认只读规则；`.git` 指针另保护实际 gitdir，畸形指针仍拒绝。额外可写根与临时根按既有直属元数据生成，不无条件保护缺失名称；不递归保护普通嵌套同名目录。准确范围见[验证矩阵](../guides/permission-command-checklist.md#默认元数据保护矩阵)。应用自己的配置、凭据、历史及安装目录不得被宽泛写授权覆盖。
- 已存在的配置别名在会话解析时绑定规范化目标；读取工具复验当前访问目标，但权限规则不自动追踪配置别名后来的重定向。配置快照与每次启动的后端物化是两件事，不承诺对抗运行中的路径替换。
- 有效权限同时供受限命令和四个仓库工具使用：前者由平台沙箱（Windows MXC / macOS Seatbelt）限制进程及子进程，后者由 RepositoryAccess 检查宿主读取。四工具仍限制在绑定仓库内，不因外部目录获授权而扩大能力；Skills 包等其他宿主访问仍归各自契约，不能概括为所有宿主 I/O 已被沙箱覆盖。
- deny 阻止目标内容读取，不等同隐藏存在性。Windows 原生验证中，父目录枚举仍能看到被拒绝目标的名称；四工具主动过滤拒绝条目，但保留聚合跳过计数。不得宣称命令与四工具的目录列表完全相同。

macOS使用固定来源Codex提取的Seatbelt后端，不依赖MXC。宿主对Mac大小写和Unicode组合形式的限制别名采用保守匹配，即使目标尚不存在也保护；该匹配只用于收紧read/deny，不通过折叠授予write。大小写敏感卷上的歧义规则也可能被明确拒绝。缺失readonly路径也受只读保护，宿主编辑工具采用同一边界；不将Windows首次创建例外推广到Mac。`include_temp=false`不自动增加Mac通用临时目录写权；系统兼容读取不能覆盖显式read/deny限制。deny限制文件内容访问，不额外承诺禁止执行已缓存系统程序或隐藏所有存在性信息。

## 工具入口

- `run_command`严格接收command、可选cwd、timeout（总执行秒数，默认30，上限86400）、yield_time_ms（单次观察毫秒数，1–30000）。不传yield维持原同步等待；传yield可先返回正在运行的命令身份。观察期限不等同执行超时。不存在权限列表、helper路径、环境覆盖、关闭沙箱或审批参数。
- `poll_command`、`stop_command`严格接收process_id、可选yield_time_ms（默认1000，同上边界）。身份由宿主生成并绑定Thread/Session，不是任意系统PID；错误归属、丢失或已驱逐身份明确拒绝。poll仅观察，stop请求停止并观察；取消poll不自动停止命令，stop已接纳后不因等待取消撤销。
- Windows 解释器由宿主选定绝对路径，命令作为独立 argv 参数传入非交互 PowerShell。宿主构造必要环境，不传播应用的模型凭据。不支持平台不冒充具有沙箱执行能力。
- Mac由宿主固定使用`/bin/sh -c`非交互执行，脚本作为单独argv，不拼入cwd；只传宿主白名单环境，不继承模型凭据、代理变量、shell启动钩子或SSH agent socket。宿主使用固定`/usr/bin/sandbox-exec`，不搜索PATH替代沙箱程序。
- shell 准备层仅对权限层已解析并准许的 cwd 生成兼容表示；可安全简化时采用普通 Windows 路径，需要扩展路径语义时保留。不为兼容 shell 改写权限规范路径或扩大目录授权，也不全局裁剪路径前缀。
- 宿主先执行控制台 UTF-8 初始化，再解析用户脚本，使语法解析错误也使用初始化后的编码。用户文本作为编码数据进入 bootstrap，不直接拼入外层语法；末语句成功/失败状态先保存，待对象格式化输出排空后才退出，解析失败默认返回1。显式 exit 和终止错误保留各自退出行为，不自动改变 ErrorActionPreference。此默认值不保证任意外部程序的自有编码或脚本主动修改编码后的输出；不依据文本内容猜编码、重试命令或改动权限。
- 通过现有受管 Worker 执行并声明 Exclusive；不新增裸跑分支。配置/参数/策略错误、后端不可用清楚失败，不自动重试、扩权或回退。
- stdout/stderr持续排空且分别有界。同步路径保留原每流2048字节头部；续接每次每流最多2048字节，保留UTF-8未完成尾字节，提供绝对byte offset、当前观察末尾及丢弃区间，不重放旧输出。后端与宿主每流增量缓冲各限64KiB，溢出丢弃旧内容并报告gap。output_pending表示宿主尚有保留输出，退出后可继续取。回执缺失或持久化失败不保证重交已消费输出。非零退出不自动推断成权限不足。
- 输出适配层仅在截断标记为真时省略末尾不完整的 UTF-8 字符；真实非法字节及未截断的不完整数据仍按 lossy 转换显示。后端字节上限、原始捕获及截断标记不变。
- 结果适配层可增加 `diagnostic` 和启动错误的 `error.message` 解释结构化事实；它们不替代或重分类 `fact`、`rejection`、exit_code、stop_reason 与 resources_reclaimed。stderr 中出现“拒绝访问”等文本不能据此伪造沙箱拒绝事实；`rejection: null` 也不证明运行中没有操作被限制。退出 0 不单独证明业务目标达成或资源已回收。

## 生命周期与历史

- Call 持久化成功后才能执行；每个 Call 只有一个 Output，继续使用现有取消、持久化和迟到结果规则。
- 结果附带`reclamation_scope`：Windows为`job_tree`，Mac为`process_group`。`resources_reclaimed`只确认该命名范围。Mac必须直接child已reap、原进程组不存在、两路输出reader退出才为true；发送TERM/KILL或root退出都不单独成立。Mac先观察退出并保留leader PID，原组无其他成员后才回收并永久停止使用该组编号；组信号被拒绝时保留未确认状态，不转为逐个成员PID发送。主动脱离原组的后代仍继承Seatbelt但可能存活，宿主hard-exit自动清理未承诺。脱组后代持管道时继续报告未确认并保留占用，不能伪造完成。
- 进程结果与资源回收分开。续接state区分running/stopping/exited，调用Output已提交不代表进程结束。原ManagedWorker持有实际Execution与Exclusive直到真实回收并退出；poll/stop走Coordination。运行期间其他仓库Worker仍被拒绝；回收结果到supervisor确认worker退出有短暂窗口，准入继续以执行域为准。无法确认启动或清理时保留占位/quarantine。
- 同一Session内可跨Turn续接。原启动Turn取消可停止命令；后来Turn取消poll仅停止观察。丢弃最后命令宿主（如Session替换）请求停止；应用退出请求全部工具停止并最多等待5秒，未确认写入诊断。句柄不跨应用重启恢复。
- 最多保留32个命令身份，优先驱逐已结束且输出已取完的记录；未读终态不自动驱逐，满额明确拒绝新启动。新Call结果不替换旧running Output，恢复不重放启动。
- 部分成功后的越界失败或取消不回滚已完成写入；恢复不自动重放旧命令，也不从历史恢复权限。
- 无PTY、跨应用持久后台会话、追加输入、人工/自动审批、授权复用和全权限产品选项。stdin和PTY沿后续方案安排，不因续接而宣称支持。

固定版本依据与原方案差异见[历史提案](../archive/2026-10-29-permission-execution-proposal.md)，复测方法见[操作清单](../guides/permission-command-checklist.md)，已结束实践的证据与边界见[收口回顾](../archive/2026-11-02-permission-practice-closure.md)。
