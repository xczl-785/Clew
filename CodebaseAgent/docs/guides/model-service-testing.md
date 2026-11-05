# 本地模型接入与人工测试流程

本文负责当前接入操作与人工验收步骤。当前工作见[STATUS](../STATUS.md)，字段见[`config.example.json`](../../config.example.json)，协议边界见[模型服务契约](../contracts/MODEL_SERVICE_CONTRACT.md)；已结束的真实样本和阶段结果见[验收归档](../archive/2026-10-10-model-access-closure.md#真实服务样本原文)。

## 清理与准备

“清理”分为三件独立的事：

1. 结束本轮回答或按Esc取消，等界面回到空闲；Ctrl+Q退出旧程序。关闭旧程序后再通过[README 的构建并安装主入口](../../README.md#构建并安装日常开发主入口)更新本机版本。
2. 用`/new`新建空白会话，保留以前历史。要删除人工测试会话，先切离该会话，再在`/sessions`选择明确的测试条目，按既有二次确认删除；不批量清空真实会话目录。
3. 要释放Strata模型缓存，使用Strata目录中的停止脚本，随后按需要重新启动。无需删除模型、分词器、GGUF或运行文件。关闭CodebaseAgent不会停止Strata服务。

为每次人工测试使用已知的小仓库，建议`tests/fixtures/repositories/rust-sample`。记录测试会话名称、当前profile、问题与结果，避免和真实研究历史混淆。

## 界面接入任意兼容服务

1. 在工程目录运行`codebase-agent --repo tests\fixtures\repositories\rust-sample`（其他目录使用 fixture 的绝对路径）。已有模型时`/models`进入选择器，输入搜索，Enter选择模型，再选择思考模式/实际档位，Enter直接回原对话；Esc逐级返回保持旧选择。成功使用的每模型思考偏好跨重启恢复，不改启动默认或profile文件策略；取消或失败不更新记忆。
2. `/configure`独立打开SDK/Custom分类的Provider列表，直接输入搜索、方向键或鼠标选择；已配置项末尾显示绿色勾选。SDK进入只有API key的弹窗，Enter/Ctrl+S保存成功直接回原对话，MiMo API与Token Plan密钥分别保存。新SDK在后台获取真实目录并补齐缺失模型；失败时到`/models`按F5明确重试，保存本身不切换工作模型。
3. Custom分类的`custom`新增入口填写接入名称、API根地址、可选API key和远端模型ID；协议默认Chat，按服务支持明确选择Responses。上下文与最大输出框为空时灰色提示`默认256k`/`默认4k`，采用262144/4096 tokens；填写纯数字覆盖，拒绝带单位或符号的粘贴。编辑已有接入显示原数字；多个profile先选择明确编辑目标，其他profile与高级字段保留。默认预算不证明服务实际窗口，真实服务窗口仍须相符。
4. Custom表单Tab选择“测试连接”，Enter或鼠标点击测试当前未保存草稿。测试最长45秒，可取消；失败保留输入，编辑草稿使旧结果失效，不落盘新key、不保存配置、不读目标仓库或写研究Thread。单次问答探针不证明工具支持或满窗口质量。选择“保存”成功后直接回原对话，随后另用`/models`选择模型；保存、测试和使用彼此独立。
5. 检查入口隔离：模型选择器按F2不进入配置，Provider列表按F3不打开旧向导，分别Esc关闭回对话。模型详情只显示Provider显示名、模型显示名及接入协议；使用长名称和窄窗口检查末尾省略号。对话F2/F3已退役，按键不应改变布局或草稿。默认、可见性、思考声明、阈值与计时等高级设置通过配置文件调整。
6. Provider配置按Ctrl+O到文件页，`o`打开、`r`重载、`b`恢复备份、`n`明确新建；恢复与新建须确认，取消确认仍在文件页，Esc返回原Provider页面并保留草稿。表单冲突保留草稿，用Ctrl+R明确重载并保留修改字段，未改字段采用最新值。界面和文件共用固定用户配置，`config path`看位置，`--config`选择单一独立文件。有效外部保存刷新列表，当前运行参数仍须选择器Enter明确应用；坏文件保留旧有效设置与错误。
7. 新对话沿用当前工作模型，恢复旧对话不自动改模型。旧历史缺思考字段或来源方言不同应通过目标请求投影继续；原生状态只在scope兼容时复用。真正历史完整性/投影失败时，选择失败页可Enter/Esc返回，或`n`明确在新对话使用；关闭不删除旧思考事实。首次缺凭据保留问题草稿；活动Turn不能配置/切换，先结束或取消并等收尾。

错误反馈检查：正式请求、连接测试和目录应区分操作并保留HTTP状态/网络类别。官方SDK的余额、密钥/端点配对、访问限制和Token Plan限额有具体提示；覆盖地址与Custom保守处理。目录失败保留已配置模型，选中已有服务也能看到后台目录错误，目录404不被当成生成不可用。可运行`cargo test --bin codebase-agent access_diagnostics`及目录/草稿本地wire回归检查文案和敏感正文不透传，不需要真实账号。

配置反馈检查：在独立测试配置触发外部版本冲突，表单应保留输入并提示Ctrl+R；文件页冲突提示r。真正共享修改列受影响模型总数和各项，PgUp/PgDn或反馈区滚轮可滚到底，不改变字段焦点。收到影响提示后编辑字段或协议，再次保存应重新提示，未修改时再次保存才提交；导航、滚动、无变化或被拒绝输入不撤销确认。同一草稿保存失败后可重试；外部配置新增受影响模型后旧表单仍拒绝保存，Ctrl+R重载后重新提示新影响范围。保存失败优先于旧测试结果，实际修改后仍排除旧revision。缺失/损坏备份提示备份不可用；凭据写入、配置写入和清理失败通过fake存储回归验证，不故意破坏真实凭据或用户配置。SDK资料刷新检查见下文。

## ChatGPT账号（SIWC）接入

账号接入采用账号登录和本地摘要。建议先用小测试仓库验证；不需要填写API key。

1. 从工程目录运行 `codebase-agent --repo .\tests\fixtures\repositories\rust-sample`。日常已有配置无需复制模板；独立测试可额外传`--config <独立文件>`。
2. 打开`/configure`，搜索ChatGPT，选择`ChatGPT账号(SIWC)`，按`Continue with ChatGPT`。在浏览器完成登录和额度共享授权，返回程序。没有自动打开浏览器时使用页面的重新打开动作。取消后可重试；不会占用或终止其他进程的回调监听。
3. 核对状态：仅身份登录应提示尚未开放共享额度；可用时确认首次ChatGPT计划提示。登录只添加接入，保持原当前模型和默认。后台读取目录后，用`/models`选择实际提供的模型和思考档位；没有none的模型不出现关闭选项，未知档位保留服务默认。
4. 新建测试会话，提问“请读取src/main.rs，解释程序入口并给出行号”，检查工具活动、真实文件结果和最终回答。再追问一次，退出重开后通过`/sessions`恢复该会话继续问；不应重新执行旧工具或丢掉上下文。
5. 用同一模型切换有效思考档位继续；切换账号、模型或协议时通过目标请求投影继续同一 Thread；仅 scope 兼容时复用原生状态。历史完整性或投影失败时保留旧会话并明确报错，可由用户另选新会话，不能丢原状态强行续问。空闲后在`/configure`断开，原记录和默认仍保留，下一请求应要求登录。重新登录同一注册后可恢复；Manage usage打开ChatGPT共享额度设置。
6. 若要验证压缩，独立启动增加`--debug-compact`，提出需要多次读取文件的任务，观察摘要后继续和重开后的上下文。摘要建立新的模型上下文；远端压缩仍延期。真实共享额度到限无需人为制造，若出现，应得到Manage usage提示。

账号保护目录为`<配置文件>.siwc/`，令牌不进入配置、研究Thread或模型缓存。离线回归入口：`cargo test --offline --lib siwc`、`cargo test --offline --bin codebase-agent siwc`及`cargo test --offline --test responses_state`。这些测试采用虚构账号、真实本地HTTP/SSE、loopback和系统保护存储，不代表真实账号与网络体验已验收。

协议参照：[账号登录](https://developers.openai.com/siwc/token-sharing-open-source/sign-in)、[模型及推理](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference)。

代理检查：系统代理支持HTTP/HTTPS分别指定；显式环境代理配置优先，`NO_PROXY`和系统绕过各按来源生效，本地服务仍直连。不需要填写或硬编码本机代理端口。浏览器未打开时，先看授权准备的HTTP状态提示；可显式运行`cargo run --offline --example siwc_discovery_check`，只访问公开授权服务资料，不读取账号凭据、不登录或调用模型。HTTP200/JSON只证明授权准备网络通，不代替登录和共享额度权限验收。失败登录不再显示随机空连接。

流式收尾人工检查：使用`codebase-agent --repo <仓库路径>`重启，先短问题，再只读工具问题和继续追问。检查结束包后的回答、工具执行与重启恢复；自动化证据见[模型协议能力](../capabilities/model-protocols.md)，故障定位使用[统一日志入口](LOGGING.md)，不再查找历史临时文件model-diagnostics.jsonl。实际线上成功仍由操作者确认。

## OpenAI普通API接入

1. 在`/configure`搜索OpenAI，选择`OpenAI API SDK`，填普通OpenAI API key并保存。它使用API额度，不登录ChatGPT或使用订阅额度；密钥按已有系统凭据机制保护，旧key不回填。
2. 保存后后台读取实际`/models`，再用`/models`选择本账号提供的文本函数工具模型。新profile默认Responses/ServiceDefault；精确模型可使用已核对官网资料，其余ID显示未确认。已知不适用成员保留在目录，未创建工作profile；F5可刷新，既有预算、默认和当前模型不变。
3. 选择模型后要求读取fixture的`main.rs`并带行号回答，检查工具结果、对话持久化以及退出后恢复继续问答。已有会话可按跨模型历史投影规则续接；具体检查见本文“跨模型续接专项验收”，不得丢弃原历史或伪造原生状态。真实调用会使用API额度，由操作者之后自行选择模型与调用范围；该接入已有离线替身验证，真实 API 验证范围见[模型能力](../capabilities/model-services.md)。

普通OpenAI API支持Responses原生思考；服务默认省略effort，显式档位按实际目录或已核对资料选择，关闭发送none。精确GPT-4.1无思考模型不发送该参数，未知ID不保证接受none。服务器拒绝或返回未支持状态时明确失败，不切换协议或静默改策略。初始输出 8192 是客户端预算。适配实现、官方依据与离线覆盖见[模型协议能力](../capabilities/model-protocols.md)，不以固定接入名称中的 SDK 推断官方 Rust SDK 支持。

OpenAI 的无凭据离线验证与覆盖边界见[模型协议能力](../capabilities/model-protocols.md)；人工操作验证只记录本次实际执行的模型和路径。

## 跨重启记忆检查

选择模型/思考并Enter成功使用后退出，再打开同一配置来源：启动依次采用`--profile`、显式启动默认、最后成功工作模型，各模型思考选项恢复有效偏好。特别检查默认为空时成功选择后重启仍恢复；取消或失败不替换last，删除/作用域失效last不任选其他服务。先前获取的目录无需刷新即可打开；缺失SDK模型时F5明确重试。取消选择或切换失败后重启，偏好不应更新。只改显示名称仍是同一身份；改变模型ID、服务稳定ID、端点、接入类型、认证或文件原思考设置，旧资料不得误用。

日常状态右侧仅显示模型名称与思考；顶部仅一行，左侧工程名称、中间容量、不再显示观察控件，窄屏缩短文字且不换行。小于12×9仍提示调整窗口。确定性布局证据可由`export_reference_renderings`导出，不需要真实API。

资料文件为所选配置旁的`<配置文件>.model-memory.json`，仅存模型资料、偏好和无明文认证的作用域指纹，可删除重建。损坏/写冲突/路径保护会提示，配置和模型仍可用；坏缓存后一次成功选择或发现可重建。不要为人工测试破坏真实配置、凭据或研究Thread；采用独立`--config`文件。问答/工具结果没有新增跨重启保存。

profile文件思考可写`{"mode":"off"}`、`{"mode":"service_default"}`或`{"mode":"enabled","effort":"high"}`，省略仍关闭。DeepSeek实际low/high/max与端点获取来源可见；MiMo仅启停，自定义必须明确方言和effort声明。日常选择不改文件思考或启动默认；思考正文目前用于保存与回传，未独立展示。SDK/自定义实际模式和协议在既有配置页核实。

## 模型资料与预算检查

此项检查客户端资料语义，不代替账号生成验收。打开`/models`，详情仍应为Provider显示名·模型显示名·协议；下方提示区分别显示上下文/输出预算与服务上限，来源为目录、官网参考或未确认。操作或目录失败时错误优先显示；窄窗口尾部省略。

SDK后台目录只为适用或未知成员补缺模型；MiMo音频记录保留在目录缓存，未配置的音频不新增工作模型。既有音频配置仍列出“不适用”，选择时说明模态原因；未知新ID标明能力未确认，不能仅因未知而拒绝选择。思考选项不再按整个SDK厂商推定。

在`/models`选中已有SDK模型按F5，应刷新该服务而不进入配置；获取中再次F5不重复请求。刷新成功显示目录资料接受的相对时间，官网核对日期独立；旧cache未记录时间应显示未知。已有预算、可见性、默认与当前工作模型不变；目录失败仍显示旧成功时间并保留资料。Custom不增加刷新入口；没有模型的SDK保留明确带服务名的获取提示。

资料字段异常时，应仍能使用有效模型和字段，在选中模型下用PgUp/PgDn逐项查看问题；搜索文字、候选及当前模型不变，正常高度同时保留预算和目录时间。实际字段与官网不同说明采用目录，坏字段则保持未知，不以官网资料遮盖。缺字段不制造问题；合法但过小的上下文不会被256k兜底，全部成员容量不足时应说明为什么没有新增工作模型。身份错误仍整目录失败并保留原成功时间。确定性回归覆盖混合坏字段、alias、partial effort、旧cache及刷新替换，不以人工云请求代替这些检查。

对新建SDK模型，使用可靠上下文窗口及精确官方非思考默认输出，不统一压成256k/4k。例如当前精确DeepSeek Flash/Pro为1048576/8192，MiMo v2.6-pro/flash为1048576/131072，实际端点较小限制仍优先。资料缺失/覆盖地址只采用262144/8192客户端兜底，Custom留空仍262144/4096。旧profile缺省为手动预算，保留数值；auto字段按目录同步更新，预留、输出预算及启动默认不自动改，即使原值恰好等于默认；思考切换不自动修改显式预算。无凭据的确定性验证见`model_metadata::tests`、`model_budget::tests`、manager的混合目录/初始化回归及selector来源/错误优先级回归。

## 服务设置和检查

在Strata目录依次运行停止脚本、上下文256K脚本、启动脚本；这一步用于需要重置缓存/确认服务窗口的人工测试，服务已就绪时不必反复重启。运行中改窗口会中断其他请求。

```powershell
Invoke-RestMethod -Uri 'http://127.0.0.1:8081/health'
```

以下为既有 Strata 测试环境示例，不是工程默认服务；其他机器按实际部署替换地址、模型和窗口：API根地址`http://127.0.0.1:8081/v1`，模型ID`qwen3.8-flash-next-iq2_xs`，256K窗口`262144`。检查status为ok、model匹配、max_context确为262144。loaded=false仅表示模型已卸载，下一次请求可能较慢。该示例api_key=false，CodebaseAgent配置可用none认证；其他服务按其实际认证要求配置。

## 接入和最小测试

启用模型示例前选择独立配置文件；默认用户级位置见[README](../../README.md)。测试用`--config`明确指定，不从启动目录或被分析仓库搜索。密钥通过环境或本机凭据引用，不写入示例配置。主推理与自动压缩使用同一运行快照。

使用`--profile`选择模型，在既有模型/配置页查看所选信息，`/models`空闲时切换。使用项目目录的PowerShell，退出旧程序后通过日常入口构建并安装：

```powershell
.\scripts\dev-install.ps1
```

如果本次需要保留日常安装版本、只测试隔离产物，可单独构建（不安装），并在下文将$manualExe改为隔离exe的绝对路径：

```powershell
cargo build --locked --target-dir target/model-preview
```

采用独立测试配置目录可避免改动原来的config.json：

```powershell
New-Item -ItemType Directory -Force tmp/manual-model-test | Out-Null
Copy-Item -LiteralPath config.example.json -Destination tmp/manual-model-test/config.json
$manualExe = (Get-Command codebase-agent -CommandType Application).Source
$manualRepo = (Resolve-Path tests/fixtures/repositories/rust-sample).Path
$manualConfig = (Resolve-Path tmp/manual-model-test/config.json).Path
& $manualExe --config $manualConfig --profile strata --repo $manualRepo
```

进入托管TUI后，可先输入“只输出17乘23的结果”，再输入“请实际读取src/main.rs和src/app.rs，说明main到配置加载的调用关系”。在主对话展开工具节点查看过程，主界面查看模型与容量。早期ask/trace命令已退役。每天使用自己的仓库时可改为其路径。

日常用户级配置若需要默认本地模型，可通过配置文件将`models.default_profile`改为`strata`。独立文件始终传`--config`；测试可始终传`--profile`，无需覆盖日常默认选择。

建议按顺序测试：

1. 普通问答：“只输出17乘23的结果。”应返回391。
2. 仓库工具闭环：“请实际读取src/main.rs和src/app.rs，说明main调用哪个函数，以及该函数再读取什么配置；给出路径和行号。”应看到工具事件，并依据文件回答main调用app::run，run调用config::load。
3. 连续提问：“刚才回答的调用关系有哪些证据？”应保留当前会话历史。
4. 运行中Esc：界面显示取消中，最终回到空闲；随后可提出新问题。
5. 服务不可用：空闲时停服务，再提问，应明确失败，不自动调用DeepSeek或其他云端。
6. 向上阅读和多行草稿：来回切换观察面板/模型时，不出现越界、重复回答或丢草稿。

模型质量与接口兼容分别判断：正确返回工具调用、usage及终态证明协议工作；回答质量、证据引用和长上下文表现由实际使用评价。

## 切换其他模型，再切换回来

提供两个层次的测试：

- 协议切换：同一本地模型在`strata`和`strata-responses`之间切换，验证应用的选择、历史与协议路径。
- 模型切换：在已配置的另一模型profile与本地模型之间切换，验证真实模型身份。DeepSeek需要本机环境提供真实key；没有key时只验收明确认证错误及原选择不被破坏，不声称另一模型推理已通过。

先完成一个Turn，记下当前模型和草稿，再输入并提交`/models`或`/model`打开菜单，方向键选模型，必要时再选思考，Enter直接使用、Esc逐级返回。列表可滚动；模型协议在既有配置页查看。缺少凭据的选项会说明原因，确认不会改变当前选择；同一profile且运行配置未变是no-op，配置变化则在选择器Enter明确应用，不另弹普通确认。

选择新添加的DeepSeek或MiMo模型；在表单录入本机凭据，或在本次PowerShell进程设置所选环境变量。环境文件不由应用加载。不将密钥粘贴到聊天/日志；仅none认证的本地测试无需凭据。

确认主界面所选模型与主对话中的后续工具过程；再次提交`/models`选择`strata`，继续问答，确认主推理和自动压缩一并回到本地。选择在当前进程保留，切换会话不重置；重启按--profile→显式默认→最后有效工作模型。活动Turn内不可切换，先Esc取消并等空闲。普通启动与显式`tui`别名都支持模型菜单；只有`tui --resume <文件>`保留旧的非受管界面，需要以--profile重启来更换模型。

## 测试结束后恢复

退出程序，恢复测试前备份的config.json或选回原默认profile；仅删除明确的测试会话/临时输出。若不再使用本地模型，可运行Strata停止脚本释放资源。任何自动清理脚本都应限定到本轮创建的路径，不递归删除模型安装目录或用户会话根目录。

独立测试结束后退出程序，以日常用户级配置启动（或明确选择原`--config`）；日常配置没有被修改。其余临时配置可保留便于复测；模型权重与原会话均不应删除。


## 记录新的接入验证

按接入方式、实际端点、模型ID、协议、思考设置分别记录目录字段、问答、工具往返、切换及重启结果；记录失败分类与实际覆盖范围，不记录密钥或思考正文。成功取得目录不等于生成或工具成功。接入专题不以满窗口或压缩质量测试为前置；结束的样本归archive，不继续累积在本操作文档。

## 跨模型续接专项验收

先检查同一Thread的SIWC/GPT→DeepSeek Chat→SIWC/GPT，再覆盖Custom与固定SDK：旧用户/助手内容、过程文字、可读思考及工具结果应继续可用；切换不执行旧工具、不新增摘要、不改写原始记录。切回兼容账号/端点/模型可复用旧原生状态；关闭并重启后目标请求应等价。不同scope、重复供应商调用编号、混合原生/普通批次需分别覆盖。

跨协议续接的自动化入口、既有通过证据和真实端点限制见[模型协议能力](../capabilities/model-protocols.md)；后续执行范围仍由[STATUS](../STATUS.md)决定。

真实端点专项核对DeepSeek缺失思考时的请求空字段、异源可读思考的接受情况，以及SIWC混合原生/可移植工具历史；HTTP失败应保留所选模型并报告该请求失败，不自动改为其他服务。容量阈值触发压缩时，含原生历史使用明确new_context checkpoint，旧日志保留密文；纯Chat历史保持旧checkpoint语义。人工测试不要把正文、思考或凭据加入诊断输出。

SIWC正文流检查：先在新建纯GPT会话验证首次及后续回复完整交付，再复测跨模型续接；附加元数据不能作为成功终态，仍需收到有效完成事件。已结束的故障与验收记录见[收束记录](../archive/2026-10-16-conversation-and-model-closure.md)。

会话列表的搜索、改名与删除验收另见[会话操作检查](conversation-testing.md)，无需在每次模型接入验收时重复执行。

### 自定义 Responses 思考与档位

新建Custom模型并选择OpenAI Responses，默认使用服务默认；旧profile不迁移。服务默认省略effort，并不保证服务开启思考。接口的`effort.supported_levels`/`default_level`作为实际资料；没有有效档位时可在对应模型profile中配置：

```json
"reasoning": { "mode": "service_default" },
"responses_reasoning_levels": ["none", "low", "medium", "high"]
```

此处是profile字段片段；列表应按该端点文档填写，不能把示例当作模型支持证明。允许的标准值为none/minimal/low/medium/high/xhigh/max；none对应关闭。接口档位优先于用户配置；没有两类资料时，手动选项标注未经验证。不支持none、include或原生回放时应明确报错，不自动删除思考或切换协议。

验收覆盖服务默认请求不带effort、显式档位、关闭、工具结果续接与压缩；Native密文以output_item.done为准，多轮与重启恢复沿现有原生状态路径，同端点/认证/精确模型才复用。显式从Responses切换Chat时清除专有档位并重置Off，不改变其他模型策略。

### 最小缓存修复的真实对照

固定同一Thread、端点、模型、思考档位及工具集，连续完成多个工具Step，期间不压缩、不编辑Skill目录。新版本首次请求改变了旧尾部目录布局，允许一次冷写入；比较后续请求的cached_tokens、cache_write_tokens、input_tokens和响应耗时，避免把首次写入混同于稳定阶段。API控制台与主线程/usage的统计范围分别记录；不以主线程累计值推断每次Step，不把子Agent和压缩请求混入同口径。

先验证固定前缀最小修复；真实目录变更导致的冷启动、完整world state、目录持久快照/变化追加及AdditionalTools继续延期。若相邻输入已稳定仍低命中，再按官方缓存诊断检查设置和服务端原因，不叠加未验证的TTL/断点/请求头改动。源码或离线前缀对比不能代替真实缓存验收。

### 自动预算与旧Sol配置采用

新SDK模型默认自动窗口/阈值。已有模型在`/models`选中后按F6采用自动预算，再Enter重新选择应用；F5用于读取最新目录。OpenAI API的gpt-6.1-sol在接口未提供容量时采用已核对的1050000文档窗口，SIWC仍使用自身目录容量。输出预留8192时，可用输入1041808，自动压缩阈值833446；保留当前请求输出预算，不自动改成128000。

需固定窗口或压缩阈值时，在配置中分别设置`context_mode: "manual"`、`compact_threshold_mode: "manual"`并填写原有数字字段；缺省模式的旧配置同样按manual处理。auto模式的数字是已接受快照，会随有效资料更新，不能只修改数字而忽略模式。automatic_context_scope/origin由客户端管理，不手填认证或密钥。

验证：首次字段缺失兜底；之后提供字段只更新auto预算；API字段优先文档；同作用域字段缺失保留已确认值；换作用域不继承；旧manual保留；F6采用、重启、再次采用结果稳定；新窗口与手动阈值冲突不写配置；已运行快照不随刷新变化，重新应用后状态栏、容量门禁与压缩共用新预算。相关测试在model_budget、model_management和model_selector，不依赖真实付费请求。
