# 本地模型接入与人工测试流程

本文记录本地模型使用流程和真实验证；实现状态由[STATUS](STATUS.md)管理，字段见`config.example.json`，协议边界见[模型服务契约](MODEL_SERVICE_CONTRACT.md)。

## 界面接入任意兼容服务

在本工程目录运行`cargo cba tests\fixtures\repositories\rust-sample`，F4打开模型管理，`a`添加模型。打开时首项“接入方式”获得焦点，左右选择自定义、DeepSeek SDK、MiMo API SDK或MiMo Token Plan SDK，按Tab继续填写显示名、模型ID、实际窗口及认证。SDK使用厂商适配与对应默认地址，思考默认关闭，可按模型设置开启，允许明确覆盖端点。自定义填写API根地址与Chat/Responses协议；模型ID与窗口按当前账号可用值填写。

MiMo API默认`https://api.xiaomimimo.com/v1/`，Token Plan默认中国端点`https://token-plan-cn.xiaomimimo.com/v1/`。两类分别添加服务，录入对应凭据；其他Token Plan区域按账号页面填写。官方说明两类凭据不能互换，见[MiMo Token Plan快速接入](https://mimo.mi.com/docs/en-US/tokenplan/Token%20Plan/quick-access)。认证失败时修复当前类型，不自动改用另一个端点。

SDK和自定义保存成不同模型，出现在同一列表，Enter切换；当前与默认规则相同。验证时可先分别`t`/`g`测试，再在一个短研究会话按SDK→自定义→SDK切换，检查模型身份、历史标记和文件证据保持。此操作不将临时选择保存为默认，也不意味着开启思考。

认证选择本机凭据并遮蔽输入API key，Windows将其保存在Credential Manager；JSON只存引用。也可选择环境认证并指定启动进程已有变量。已有服务可复用；F6展开高级项。Responses仍固定关闭思考；Chat的思考设置见下节。Tab/↑↓移动、←→选择、Ctrl+S保存。

返回列表后，`t`运行普通问答测试，`g`运行工具往返测试，两种结果分别判断。测试使用固定小问题和内置工具替身，不读取目标仓库、不写研究会话；最长45秒，Esc取消。取消仅终止本地等待，服务端是否停止未确认。结果过期须重新测试；未测试也允许使用。

Enter使用所选模型，`s`设下次启动默认。保存、测试、使用、设默认是独立操作。之后Esc返回问题框，先问“只输出17乘23的结果”，再问“请读取src/main.rs和src/app.rs，说明调用关系并给出路径和行号”。默认设好后，下次只需`cargo cba <你的仓库路径>`。

`e`编辑、`d`确认移除；`c`进入配置页，`o`打开同一JSON、`r`重载、`b`恢复备份、`n`确认新建空配置。默认文件为`$env:LOCALAPPDATA\CodebaseAgent\config.json`，`cargo run -- config path`查看路径；`--config`只选择另一份文件，不合并。界面保存直接写这份文件，手工保存有效JSON后列表自动刷新；当前运行参数有变化时须确认应用，同一Turn始终用原快照。文件改坏保留上次有效配置，修好后重载；表单冲突保留草稿。

首次无模型、坏配置或缺凭据可留在界面修复，F1查看完整键位。下文保留Strata可重复样本，模型效果与终端手感由用户评价。

## 开启Chat思考与读取档位

1. F4选择模型，按`e`编辑。“思考模式”可选关闭、服务默认、开启；原配置缺少字段时仍关闭。服务默认可能开启思考，默认强度由服务决定。
2. DeepSeek SDK开启后可选默认强度或`low/high/max`；MiMo API与Token Plan只提供启停，没有独立强度档位。自定义Chat先按F6声明DeepSeek或MiMo兼容方言，再设置模式；未知服务不自动猜测，Responses暂不开启。
3. DeepSeek保存后可在列表按`m`或编辑页按F7明确读取模型元数据。界面区分接口获取、SDK官方声明与自定义用户声明；读取失败不覆盖此前数据，也不表示模型不支持。此操作只查询能力，不生成回答。
4. Ctrl+S保存，再在列表Enter使用；保存不会自动替换正在运行的策略。若旧会话缺少续接所需的思考状态，应用会拒绝切换并保留原模型；先返回问题框输入`/new`，再选择开启思考的模型。
5. 新会话先做普通问答，再做工具往返，随后重启恢复会话继续提问。同方言SDK与自定义之间可续接；换到不兼容方言或Responses时需新会话。关闭思考保留已有状态，不删除历史。

思考内容保存用于协议续接，目前不单独展示其正文；显示思考与开启生成是两回事。界面和文件共用同一配置：模型profile的`reasoning`可写`{"mode":"off"}`、`{"mode":"service_default"}`或`{"mode":"enabled","effort":"high"}`；MiMo开启不填写effort。自定义服务的`reasoning`声明示例为`{"dialect":"deepseek","supported_levels":["low","high","max"]}`或`{"dialect":"mimo","supported_levels":[]}`。手工修改后仍按原来的文件重载与确认应用流程处理。

## 2026-10-09 Chat思考技术样本

MiMo Token Plan共3次短生成请求、9.07秒：SDK开启思考的工具往返，以及同方言自定义Chat恢复后续问通过；工具助手的思考状态已持久保存。测试使用隔离会话，用户配置字节保持不变，未修改原凭据或会话。没有MiMo API请求，也没有追加严格391质量样本。DeepSeek测试未取得可用凭据，因此没有发出/models查询；能力来源保留官方声明，不宣称真实元数据获取或DeepSeek生成验收。这些样本不替代终端交互与满窗口质量验收。

“清理”分为三件独立的事：

1. 结束本轮回答或按Esc取消，等界面回到空闲；Ctrl+Q退出旧程序。关闭旧exe后才能更新默认debug程序。
2. 用`/new`新建空白会话，保留以前历史。要删除人工测试会话，先切离该会话，再在`/sessions`选择明确的测试条目，按既有二次确认删除；不批量清空真实会话目录。
3. 要释放Strata模型缓存，使用Strata目录中的停止脚本，随后按需要重新启动。无需删除模型、分词器、GGUF或运行文件。关闭CodebaseAgent不会停止Strata服务。

为每次人工测试使用已知的小仓库，建议`tests/fixtures/repositories/rust-sample`。记录测试会话名称、当前profile、问题与结果，避免和真实研究历史混淆。

## 服务设置和检查

在Strata目录依次运行停止脚本、上下文256K脚本、启动脚本；这一步用于需要重置缓存/确认服务窗口的人工测试，服务已就绪时不必反复重启。运行中改窗口会中断其他请求。

```powershell
Invoke-RestMethod -Uri 'http://127.0.0.1:8081/health'
```

当前提供的服务参数：API根地址`http://127.0.0.1:8081/v1`，模型ID`qwen3.8-flash-next-iq2_xs`，256K窗口`262144`。检查status为ok、model匹配、max_context确为262144。loaded=false仅表示模型已卸载，下一次请求可能较慢。当前api_key=false，CodebaseAgent配置可用none认证，不需要用户填写占位密钥。

## 接入和最小测试

启用模型示例前选择独立配置文件；默认用户级位置见[README](../README.md)。测试用`--config`明确指定，不从启动目录或被分析仓库搜索。密钥通过环境或本机凭据引用，不写入示例配置。主推理与自动压缩使用同一运行快照。

使用`--profile`选择模型，F3查看身份，F4空闲时切换。使用项目目录的PowerShell，退出旧程序后先构建：

```powershell
cargo build --locked
```

若默认exe正在运行且Windows拒绝覆盖，可先使用隔离构建：

```powershell
cargo build --locked --target-dir target/model-preview
```

采用独立测试配置目录可避免改动原来的config.json：

```powershell
New-Item -ItemType Directory -Force tmp/manual-model-test | Out-Null
Copy-Item -LiteralPath config.example.json -Destination tmp/manual-model-test/config.json
$manualExe = (Resolve-Path target/debug/codebase-agent.exe).Path
$manualRepo = (Resolve-Path tests/fixtures/repositories/rust-sample).Path
$manualConfig = (Resolve-Path tmp/manual-model-test/config.json).Path
& $manualExe ask --config $manualConfig --profile strata --repo $manualRepo '只输出17乘23的结果。'
& $manualExe trace --config $manualConfig --profile strata --repo $manualRepo '请实际读取src/main.rs和src/app.rs，说明main到配置加载的调用关系。'
& $manualExe --config $manualConfig --profile strata --repo $manualRepo
```

最后一条进入托管TUI，F2查看工具事件，F3查看当前profile/模型与容量。`trace`只输出事件，不输出回答正文；`ask`只输出回答。每天使用自己的仓库时可改为其路径。

日常用户级配置若需要默认本地模型，可在列表按`s`，或把`models.default_profile`改为`strata`。独立文件始终传`--config`；测试可始终传`--profile`，无需覆盖日常默认选择。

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

先完成一个Turn，记下当前模型和草稿，再按F4打开菜单（或提交`/models`、`/model`），方向键选择、Enter确认、Esc关闭；F4适合保留已经输入的多行草稿。窗口很小时用PgUp/PgDn滚动详情查看完整模型名/协议。缺少凭据的选项会说明原因，确认不会改变当前选择；同一profile且运行配置未变是no-op，配置变化则确认应用。

选择新添加的DeepSeek或MiMo模型；在表单录入本机凭据，或在本次PowerShell进程设置所选环境变量。环境文件不由应用加载。不将密钥粘贴到聊天/日志；仅none认证的本地测试无需凭据。

确认F3中的新身份与后续工具事件；再次按F4选择`strata`，继续问答，确认主推理和自动压缩一并回到本地。选择在当前进程保留，切换会话不重置；重启仍按配置默认值/--profile。活动Turn内不可切换，先Esc取消并等空闲。显式`tui`命令不提供热切换，日常无子命令的托管入口支持菜单；显式入口改用--profile重启。

## 测试结束后恢复

退出程序，恢复测试前备份的config.json或选回原默认profile；仅删除明确的测试会话/临时输出。若不再使用本地模型，可运行Strata停止脚本释放资源。任何自动清理脚本都应限定到本轮创建的路径，不递归删除模型安装目录或用户会话根目录。

独立测试结束后退出程序，以日常用户级配置启动（或明确选择原`--config`）；日常配置没有被修改。其余临时配置可保留便于复测；模型权重与原会话均不应删除。

## 已取得的真实服务证据

2026-10-07，使用本机服务、未发送Authorization：

- health：status ok、max_context262144、指定Qwen模型、api_key false。
- Chat普通请求：reasoning_effort none，max_tokens64，返回391、finish_reason stop、usage，约1.52秒。
- Chat SSE工具调用：返回read_file、JSON参数path=src/main.rs、调用ID、finish_reason tool_calls、usage及[DONE]，约6.22秒。
- Responses直接普通请求返回391/status completed/usage，约0.3秒；SSE工具探测返回function_call及response.completed完整output，约3.45秒。
- 阶段1修复后应用端trace：真实仓库工具闭环完成，包含模型请求、工具入队/执行/结果提交及turn_completed，终态completed。ask样本正确给出main→app::run→config::load，引用src/main.rs:7和src/app.rs:3。
- 启动级profile来回切换：本地Strata→DeepSeek→本地Strata，三个ask请求均返回391；DeepSeek仅使用本地已有环境配置，临时运行目录中的凭据副本在验证后立即删除，未提交或回显密钥。此证据验证profile路由，不代替TUI菜单交互验证。
- 阶段2确定性会话回切：同一Thread创建3个Session，12条旧用户/工具/回答事实保留，共享执行runtime完成计数1→2→3；UI测试验证草稿、历史锚点、当前选择no-op/不可用/运行拒绝及fresh计量。118项bin回归、模型专项与宽窄短窗独立复核通过。实际TUI手感仍由用户人工验收。

2026-10-08补充：Responses应用ask返回391；仓库trace通过5次模型请求完成工具闭环，终态completed。同一隔离持久Thread执行Chat→Responses→Chat，后两次回答正确保留`cedar-391`标记、main→app::run→config::load及文件证据，包含旧工具调用/结果历史。全套测试通过（lib39、bin119通过/1忽略及集成测试），Clippy、fmt、编译及独立只读协议复核通过。

直接API探测和应用端验证分别记录；以上等待时间只表示本次样本，未进行256K满窗口质量测试。实际TUI手感由用户人工验收。隔离构建时，将上述manualExe改为`target/model-preview/debug/codebase-agent.exe`。

2026-10-09，使用本机已有MiMo Token Plan凭据进行约7个有界请求，SDK实际经genai MiMo适配器，用户配置字节保持不变：

- 默认API端点首次返回认证失败；核对后明确使用Token Plan原端点，不在产品中自动回退或混用两类凭据。
- Token Plan SDK普通问答已认证并接收完整响应，但未满足严格“全文等于391”的样本条件；保留该失败，不放宽通过规则。
- Token Plan SDK工具往返通过；同一隔离fixture Thread执行SDK→原自定义→SDK，三个新Session通过，回切联调约14.90秒。
- 没有适用的MiMo API凭据，API接入仅采用确定性本机wire验证，不宣称真实API验收。DeepSeek SDK真实云端测试未在此样本范围内。

本轮样本验证SDK传输、工具往返与回切，不证明所有问答样本、满窗口或思考模式质量。真实联调是显式忽略测试，普通测试不会调用云端。

同日用户确认本轮验证通过，包含接入方式首项与初始焦点调整；本轮交互验收关闭。后续接入优化范围见[模型管理方案第12节](proposals/model-service-management.md)，思考开启和满窗口质量未因此标记完成。
