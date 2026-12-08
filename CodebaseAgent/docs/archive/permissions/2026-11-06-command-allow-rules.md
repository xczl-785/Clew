# 命令免审批规则对照与CBA候选清单

历史说明：固定版本调查/候选记录，不是CBA当前规则或实施授权。CBA后续已交付的差异与取舍见[历史包](README.md)及[收口记录](../closed/2026-11-06-permission-approval-ui.md)；现行语义由[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)拥有。

本页是用户要求的只读调查与推荐，不是已实现规则或实施授权。CBA基线为`39f0ffc2d9e8a9041550e0e7b32a5732dd4db1b7`；本地Codex为`013972416711fafcc05fee618d42d22d1a4e3c7c`，DeepSeek Harness为`619162c7f8a7f028e2e23f559ceef11822770f2d`。后二者是用户本地学习分支，对外链接使用其实际fork remote，不将这些SHA冒作官方发行版。OpenCode本地无仓库，调查官方源码固定提交`2658ec02c848ce7e5bd618ee2e18256c5c0992db`。本轮未构建、未运行参考项目测试、未调用真实模型；测试仅作为静态证据。

用户随后将关注点明确到“普通命令沙箱直跑与完整命令策略判定”，当前推荐路线已归[命令执行策略计划](command-execution-policy-plan.md)。本页保留固定版本事实及当时的只读清单候选，不再将扩充字面白名单作为当前实施目标。

## 主要差异

免审批、允许执行与关闭沙箱是三个决定。不能把任一项目的“可运行命令”全部列成安全命令白名单，也不能因某条命令免审而自动提升资源权限。

| 工程 | 默认决策 | 命令解析与执行边界 |
| --- | --- | --- |
| CBA | trim后完整字符串只允许`pwd`、`Get-Location`、`git status --short`、`git diff --stat`、`git diff --check`；其余标为需审批，由模式／当前批准继续决策 | 不解析命令语法，相似前缀、附加参数不免审。免审仍走当前文件／网络权限与执行后端 |
| 本地Codex | 此提交的fallback不是一般safe-list。OnRequest对未判危险、未请求升级的普通命令允许执行；UnlessTrusted对未命中显式规则的命令要求审批。危险命令及未实际启用沙箱却要求受管文件限制等分支另行Prompt／Forbidden | 依赖真实沙箱。Bash可拆字面命令的管道／复合语句；动态替换、重定向等不作为可拆前缀授予依据。解析失败可退回整个shell argv继续做策略判定，并不一律拒绝执行。所有片段均命中显式Allow规则才可得到绕过沙箱的规则效果 |
| 本地DeepSeek Harness | bash／pwsh没有按命令文本划分安全清单，普通调用带当前文件沙箱运行；显式`sandbox_permissions`扩大档位才走升级审批。分发默认workspace-write＋ask；服务自身未配置时默认read-only | shell解释复合语法，沙箱控制文件影响。该SandboxMode明确不表达网络和进程可见性约束，不能将其“有沙箱”等同CBA的文件＋网络边界 |
| OpenCode固定官方dev提交 | 已采用v2，工具名shell。schema默认`action=* resource=* allow`，再对read `.env`／`.env.*`设ask、`.env.example`allow。属于操作／资源许可，不是安全命令表 | 扫描命令各段及识别的目录，按shell资源规则请求许可；opaque分析结果直接报错。此工具链未以许可结果切换文件／网络沙箱，环境可以另行提供隔离，不能把进程监管当OS沙箱 |

证据：CBA[字面清单](../../../src/tools/approval.rs) L79、[测试](../../../src/tools/approval.rs) L380、[文件／网络执行](../../../src/tools/run_command.rs) L217；Codex[fallback](https://github.com/xczl-785/codex/blob/013972416711fafcc05fee618d42d22d1a4e3c7c/codex-rs/core/src/exec_policy.rs#L777-L860)、[显式规则与沙箱](https://github.com/xczl-785/codex/blob/013972416711fafcc05fee618d42d22d1a4e3c7c/codex-rs/core/src/exec_policy.rs#L442-L455)、[Bash字面语法](https://github.com/xczl-785/codex/blob/013972416711fafcc05fee618d42d22d1a4e3c7c/codex-rs/shell-command/src/bash.rs#L24-L97)；DSH[普通执行](https://github.com/xczl-785/deepseek-harness/blob/619162c7f8a7f028e2e23f559ceef11822770f2d/packages/shell/tool-bash/src/index.ts#L330-L347)、[扩大与一次批准](https://github.com/xczl-785/deepseek-harness/blob/619162c7f8a7f028e2e23f559ceef11822770f2d/packages/sandbox/sandbox/src/escalation.ts#L157-L187)、[沙箱词汇边界](https://github.com/xczl-785/deepseek-harness/blob/619162c7f8a7f028e2e23f559ceef11822770f2d/packages/sandbox/sandbox/src/index.ts#L24-L29)、[分发默认](https://github.com/xczl-785/deepseek-harness/blob/619162c7f8a7f028e2e23f559ceef11822770f2d/packages/bundle/base/cordis.patch.yml#L166-L205)。

## OpenCode版本及规则细节

- schema默认与[规则匹配实现](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/permission.ts#L94-L103)分别负责初值和逐项判定；后匹配规则生效，未匹配为ask。[默认字段](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/schema/src/agent.ts#L39-L51)。
- 配置deny先于saved allowance与unattended批准检查，后者不能覆盖已有deny。[许可流程](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/permission.ts#L176-L208)。
- shell按命令段授权，不只检查开头；目录识别主要针对cd／pushd等，不是给所有程序所有文件参数自动施加统一读取规则。[shell入口](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/tool/plugin/shell.ts#L114-L140)、[解析与opaque错误](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/shell/parse.ts#L162-L247)。
- `git:2`、`python:2`等ARITY用于建议保存授权的前缀长度，不是将git或python判断为安全。[解析定义](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/shell/parse.ts#L80-L83)。
- Explore的shell只读要求来自prompt，许可配置仍允许shell，不能把它作为只读命令强制检查的先例。[内置Agent](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/core/src/plugin/agent.ts#L74-L93)。
- 同SHA的[permissions文档](https://github.com/anomalyco/opencode/blob/2658ec02c848ce7e5bd618ee2e18256c5c0992db/packages/web/src/content/docs/permissions.mdx#L172-L187)仍含v1 bash配置及doom_loop／external_directory默认ask描述，与当前v2 schema有衔接差异。本页主表按固定源码，不把这份旧描述混入v2结论，也不泛化到其他发行版本。

## 初次推荐清单（后续路线见本轮计划）

以下推荐是在保持CBA现有Ask审批语义、文件／网络沙箱和最终启动门禁的前提下，减少纯读操作审批；不扩权、不改变Full Access，也不增加持久规则DSL。

| 推进层次 | 命令候选 | 接纳条件 |
| --- | --- | --- |
| 第一批：扩固定完整字符串 | `git --version`、`rg --version`、`git status --porcelain=v1`、`git ls-files`、`git rev-parse --show-toplevel`、`git diff --name-only`、`git diff --name-status` | 与现有五条相同，只匹配完整字符串；未列出的参数／语法仍审批 |
| 第二批：文件查看 | POSIX `ls/cat/head/tail/wc/stat`；PowerShell `Get-ChildItem/Get-Content/Get-Item/Test-Path/Get-FileHash` | 仅完整识别的单条字面argv，按具体命令列允许选项和操作数。PowerShell优先`-LiteralPath`、只处理文件系统路径，不接脚本块／表达式；执行仍受当前资源权限约束 |
| 第二批：文本搜索 | `rg`文件枚举与文本搜索 | 明确允许flags与参数位置；排除`--pre`等启动外部程序能力，未知flags继续审批 |
| 第二批：Git只读子集 | `status/diff/log/show/ls-files/rev-parse`的具体读操作 | 子命令独立限制flags；diff／show关闭外部diff和textconv，排除输出文件、配置覆盖等扩展。不是放行任意`git *` |
| 继续审批：写入与联网 | `git add/commit/checkout/restore/reset/clean/push/fetch/pull`、文件写入／删除、`curl/wget`和PowerShell联网命令 | 不把这些动作归入纯读免审；审批结果仍只准入对应动作 |
| 继续审批：执行项目代码 | `cargo test/build`、npm／pnpm脚本、`dotnet test`、解释器执行、`find -exec/-delete`、`xargs`、sed／awk可执行或写入形式 | 构建测试能执行项目代码，不能因常用就判为纯读安全 |
| 首版继续审批：复杂语法 | 管道、`&&/||/;`、重定向、命令替换、动态表达式 | 不做不完整的首段／前缀匹配。当前不需要建设通用shell AST平台；有真实需求后再支持全部片段判定 |

第二批是候选范围，不是可以直接将工具名称加入allow的成品规则；每种命令需要确定允许参数。最小实施只做第一批，并保留参数／复合命令不得误命中的回归；随后按实际高频需求补有限字面argv识别。

Codex／DSH的“多数普通命令在沙箱内直接执行”可以作为另一种交互政策提案，包括构建测试，但它改变的是审批范围，而不仅是补几条只读命令。本页不把它混入推荐清单，也不授权改变CBA当前Ask含义。相关持久规则平台候选仍归[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#三级权限审批的范围外增强)。
