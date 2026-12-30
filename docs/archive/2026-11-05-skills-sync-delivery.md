# S22-D Skills同步交付记录（2026-11-05）

本记录保存实施基线、固定验证及交付限制，不拥有当前阶段；状态只看[STATUS](../STATUS.md)，现行语义归[Skills规则](../../capabilities/skills-local-packages.md#行为规则)。原[调查](../archive/skills/2026-11-05-skills-sync.md)与[渐进计划](../archive/skills/skills-sync-plan.md)保留决策来源。本专题已由用户明确验收，收口证据如下。

## 用户验收与收口

2026-11-05用户在两轮实际测试后明确确认“skill部分算是通过了”，S14与S22-D共同关闭。实现`65f0d4d`、新会话首次预检修复`ffe0c98`均已推送并替换本机；旧“待验收”描述仅表示下文各次交付当时的状态。原计划及固定调查归入[Skills历史包](skills/README.md)，不再作为活动队列。

人工证据来自`thread-17004-1793868201005324400-4.jsonl`：

| 轮次 | 持久事实与模型反馈 | 用量观察 |
| --- | --- | --- |
| 1 | seq5记录problem-framing完整正文；seq6首次完整目录3项；回答确认实际收到正文，Turn完成 | input4798，cache-read0，cache-write3442 |
| 2 | seq12记录fresh-analysis与external-exploration完整正文；seq13只变更skill_catalog分区，目录新增external-exploration；回答确认两份正文，Turn完成 | input7323，cache-read3442，cache-write3303 |

fresh-analysis的agents/openai.yaml明确`allow_implicit_invocation: false`。模型自动发现目录按契约不列仅显式包，UI仍可精确选择，显式正文已经送达；“目录未列出”与“未读取”不同，此处不是漏扫描或缺少工具。第二轮有实际缓存读取，但该样本不证明所有Provider或长对话缓存收益，也不能单凭跨Turn目录更新区分watcher与每Turn补扫；原生watcher独立路径证据沿下文确定性测试保留。用户验收不被扩大为所有平台/文件系统无遗漏。

本轮原监控/刷新、目录发布和World State接入没有剩余Deferred欠项。S18、S23、S24-D、S25、S27、S30、S31仍属明确排除的后续增强，范围和启动条件唯一归[Skills Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/SKILLS_DEFERRED.md)。World State字段级更新和持久存储优化亦保留独立条件；不因本次验收自动启动或关闭。文档收口只做静态检查，未重跑Cargo或调用模型。

## 基线与渐进执行

用户明确接受整体方案并授权连续实施。开始于`e445d3d`，工作区干净；未重置、清理或覆盖其他工作。原已编译Skills runtime基线11项通过。纯测试先写，但首次新测试执行被并行接口尚未接齐及本地化schema中间态编译阻塞；不把这些编译失败描述成已观测行为红。阶段回归实际暴露共享容量误判与旧目录前缀断言，修正后重新验证。

第一阶段保留原来源、有界扫描、规范路径身份、显式选择/读取、Turn授权和执行域。发现revision独立于授权generation；stamp识别实例及代次，迟到结果拒绝；owned刷新门禁留在监督worker及结果中，取消等待不提前放行新扫描。手动force、自动失效与每Turn补偿沿统一准入；容量/冲突按真实错误码延后。

第二阶段将目录送入已有World State的skill_catalog分区，首次完整、不变无新增、变化追加；撤回空目录、unverified与omitted分开。删除旧假用户目录前缀，普通请求不再回写历史manifest状态。当前显式要求仍复验，正文按需最新，不因目录刷新全部注入。

第三阶段复用notify 8.2.1，保留CC0许可及来源，不复制参考仓实现。应用wrapper合并200ms事件，观察已知根/最近存在祖先/授权链接目标；error/rescan失效、Access及无关路径过滤。Drop阻断应用回调并join本方worker，notify自身后端退出仍由库负责，不声称已经同步join其内部OS线程。生产SessionFactory显式启用监控；库fixture默认无隐式线程。

第四阶段检查压缩、恢复、子方、UI及真实模型。UI只有当前owner的可取消Future，不持有Agent/History；慢扫描不阻塞输入，真正接纳后才报告完成。三语提示区分排队/刷新中/完成/未核实。压缩尾部刷新后捕获一次当前状态，同份参与replacement计量、checkpoint及安装，覆盖摘要期间修改/删除目录。

## 聚焦复核与修正

- 第一/二阶段复核发现：摘要期间目录变化后，原压缩代码仍用prepared旧snapshot；已改成最终刷新后捕获，新增修改/删除回归，checkpoint和首请求不得靠额外delta修补。
- 发现父子共享容量占满时自动刷新可能使整Turn失败；已按该次准入返回的结构化code区分Deferred，不依据事后runtime快照猜原因。
- 不完整扫描中未知path原错误为UnknownSkill，可能混淆未核实与删除；已改成IncompleteCatalog，完整确认删除后才UnknownSkill。两根部分失败的整体last-good策略有集成回归。
- 所有继任路径保持原权限执行者；目录说明、历史正文、父方使用线索均不构成新增授权。

## 验证

扩大回归已完成；真实模型及安装结果在实际完成后补记。已取得的阶段证据包括：Skills库52项（含7项Windows真实监控）通过；共享容量修正单项通过；UI/应用阶段631通过、18忽略；定向命令续接2、Skills压缩3、Skills运行时11、同步2及生命周期3通过。新增两根失败回归和线上探针后，以最终执行结果为准，不用这些早期数量覆盖后续修改。

本地原始日志在忽略目录`.scratch/skills-stage12.log`、`.scratch/skills-integration.log`、`.scratch/skills-all-tests.log`；不提交包含临时路径或运行细节的原始日志作为系统事实。

## 保留边界与后续归属

- 每Turn完整核对服从Exclusive/容量，未完成时只保留待刷新与未核实说明；普通Step按失效，重试冻结。监控不承诺所有文件系统无漏报，force及新Turn完整核对提供补偿。
- 整个来源集合完整后替换last-good，未做按根版本合并；解析已确认坏包仍隔离，临时I/O不冒充删除。
- 正文修改不自动重注入，目录元信息/策略不变不因正文改动重发目录；历史正文仍属原事实，实际读取取当前文件。
- 字段级目录差量及持久存储优化沿World State既有Deferred，需实测成本触发；动态ToolSpec仍归S23；角色、其他UI元数据、脚本安装/审批、远端来源分别保留S18/S24-D/S25/S27。
- 按根局部接纳归S30；非原生/受限来源持续观察归S31，启动条件由SKILLS_DEFERRED维护。长期持续轮询所有资源及新的通用插件平台不属于必做队列。

完整S22-D与其S14别名须由用户体验及机制复核后才能关闭；当前不得提前记为Closed。

### 最终扩大回归

`cargo test -j 1 --tests --no-fail-fast -- --test-threads=1`覆盖60个目标：1341通过、1项既有CLI失败、34忽略。库405通过；应用631通过、19忽略；同步集成3项和生命周期3项通过。其余目标在本次完整执行中验证，不用原阶段数量推断。

唯一失败为`cli_views::startup_workspace_uses_process_directory_or_explicit_relative_override`，仍断言旧的`Conversation catalog unavailable: StateInsideRepository`字串，实际输出为既有用户可读启动保护提示。前序4项CLI边界中的另外3项日志stderr失败本轮未复现；当前执行权限环境已改变，未据此声称本轮修复CLI。未修改或弱化该无关断言。

扩大运行时两个已删除的probe import warning来自构建当时的源码，后续仅清理unused imports及逐Turn trace切片；实际线上探针重新构建最后版本，不用旧日志冒充其执行。

### 有界真实模型探针

显式运行默认ignored的`skills_live_check::live_skills_catalog_sync`，使用本会话此前可用的`model-11`/`gpt-6.1-sol`；只发送自有临时目录的合成Skill元信息，不发送真实工程内容，模型工具集为空。4个Turn均一次尝试，无失败自动重跑，完整测试退出0。原始安全报告在忽略目录`.scratch/skills-live-sync.json`。

| Turn | 情形与实际回答 | input tokens | cache read/write | output tokens | 耗时ms |
| --- | --- | --- | --- | --- | --- |
| 1 | 首次：S22_ALPHA | 1156 | 0/0 | 7 | 12767 |
| 2 | 无变化：S22_ALPHA | 1232 | 0/0 | 7 | 7268 |
| 3 | 更新描述：S22_BETA | 1475 | 0/0 | 8 | 4894 |
| 4 | 删除：S22_ABSENT | 1645 | 0/0 | 9 | 4950 |

本地捕获目录更新次数`[1,1,2,3]`，请求历史前缀保持；没有工具调用或正文注入，配置原始字节前后相同。此样本只证明目录发布及模型识别，无实际缓存命中，不能宣传命中率改善；缓存和真实长任务体验仍须用户验收。原有真实正文读取对照探针继续默认ignored，本轮不扩大调用范围。

### 版本与安装

实现提交`65f0d4d`已推送origin/master。`scripts/dev-install.ps1 -NoPathUpdate`退出0，应用与MXC helper分别构建，已替换Windows debug日常安装，PATH未改。构建和`C:\Users\Admin\.cargo\bin\codebase-agent.exe`的SHA-256均为`061712c165275b3e20bf6374ee772c098ceca9038b40a6389bb0116fde111e73`；notify许可材料已在安装目录核对存在。

最终`cargo fmt --all -- --check`及差异检查通过。默认忽略的旧正文对照及其他平台/外部服务专项不据此宣称通过。用户尚未验收，S14/S22-D继续作为活动验收交接；没有自动启动S30/S31或其他Skills增强。

### 验收反馈：新会话首条Skill提交被过早预检

用户截图出现提交前`IncompleteCatalog`。实际运行日志显示后续提交`skills_loaded: 1`，Thread的World State目录`complete: true`并含目标包；这证明后续读取成功，但提交前失败没有日志事件，不能据此还原截图的精确时间或排除所有其他原因。

源码和确定性回归定位到本轮引入的启动顺序缺口：空白页已预检成功，创建正式Agent后绑定全新、尚无目录的SkillsSession，自动重投首条消息先于后台扫描完成，又一次预检返回`IncompleteCatalog`。旧版在进入对话时await扫描，本轮改后台刷新后漏掉自动投递等待。新增回归在修复前因队列提前消费失败；修复使自动首条及队列启动等待首次扫描结束，已有完整目录的刷新继续可用，真正不完整的首次扫描仍释放等待并保持原错误。

修复后`cargo test --offline -j 1 --bin codebase-agent tui:: -- --test-threads=1`为427通过、9项既有忽略；包含两个新增启动回归和已有目录刷新不阻塞断言。格式及差异检查通过，`scripts/dev-install.ps1 -NoPathUpdate`退出0，安装与构建产物SHA-256均为`7e491a32d3fb54e6005e6da467ac687b412b80b7b0274ed1cbf62d6dc6b514a7`。本修复未调用真实模型；用户重启后复验新对话首条显式Skill提交，整体验收仍待确认。
