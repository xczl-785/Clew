# 本地模型接入与人工测试流程

本文记录本地模型使用流程和真实验证；实现状态由[STATUS](STATUS.md)管理，字段见`config.example.json`，协议边界见[模型服务契约](MODEL_SERVICE_CONTRACT.md)。

## 界面接入任意兼容服务

1. 运行`cargo cba tests\fixtures\repositories\rust-sample`。已有模型时F4进入选择器，输入搜索，Enter选择模型，再选择思考模式/实际档位，Enter直接回原对话；Esc逐级返回保持旧选择。成功使用的每模型思考偏好跨重启恢复，不改启动默认或profile文件策略；取消或失败不更新记忆。
2. 新增接入用`/configure`或选择器F2，再按`a`。首项左右选择custom、DeepSeek SDK、MiMo API SDK或MiMo Token Plan SDK；Tab填写用户名称、认证与地址，Enter/Ctrl+S保存并获取目录。SDK提供默认地址并允许覆盖；MiMo API与Token Plan分别保存密钥，不自动互换。密钥默认遮蔽且旧值不回填；环境来源只填变量名。
3. 目录页Enter/空格选择可见模型；未配置模型会进入参数补全。实际目录缺窗口/输出上限时须手填，已提供值显示来源；Ctrl+S保存返回目录。id-only只证明ID可发现，不能据此猜容量。目录不支持时`a`手動填写模型；F6高级容量、阈值和计时可调。自定义Chat思考声明在接入高级字段，Responses仍不开启。
4. 目录页`p`编辑参数，`r`刷新（20秒、Esc取消），`s`设启动默认，`t/g`分别测试问答/工具（45秒、Esc取消）。结果独立显示，已配置不等于测试成功；未测试仍允许使用。测试不读目标仓库或写研究Thread；已获取目录重启后直接恢复，显式刷新才联网；目录失败保留同作用域缓存，认证/端点/版本变化拒绝迟到结果，目录缺项不删已有模型。
5. 按`f`保存可见性并回原选择器，选择工作模型及思考后Enter直接使用。接入列表`e`编辑、`d`确认删除（引用模型也删除，默认清空/当前停止，原会话保留），Esc回选择器。共享接入修改失败提示受影响模型，再保存才确认；失败保留输入。保存、测试、使用与启动默认分开。
6. 接入配置按`c`到文件页，`o`打开、`r`重载、`b`恢复备份、`n`明确新建。界面和文件共用固定用户配置，`config path`看位置，`--config`选择单一独立文件。有效外部保存刷新列表，当前运行参数须选择器Enter应用；坏文件保留旧有效设置与错误，表单冲突保留草稿。
7. 新对话沿用当前工作模型，恢复旧对话不自动改模型。若旧历史缺思考状态或方言不兼容，选择失败页可Enter/Esc返回，或`n`明确在新对话使用；关闭不删除旧思考事实。首次缺凭据保留问题草稿；活动Turn不能配置/切换，先结束或取消并等收尾。

## 跨重启记忆检查

选择模型/思考并Enter成功使用后退出，再打开同一配置来源：启动依次采用`--profile`、显式启动默认、最后成功工作模型，各模型思考选项恢复有效偏好。特别检查默认为空时成功选择后重启仍恢复；取消或失败不替换last，删除/作用域失效last不任选其他服务。先前获取的目录无需刷新即可打开；`r`明确刷新。取消选择或切换失败后重启，偏好不应更新。只改显示名称仍是同一身份；改变模型ID、服务稳定ID、端点、接入类型、认证或文件原思考设置，旧资料不得误用。

日常状态右侧仅显示模型名称与思考；顶部仅一行，左侧工程名称、中间容量、右侧观察控件，窄屏缩短文字且不换行。F3核对完整身份；小于12×9仍提示调整窗口。确定性布局证据可由`export_reference_renderings`导出，不需要真实API。

资料文件为所选配置旁的`<配置文件>.model-memory.json`，仅存模型资料、偏好和无明文认证的作用域指纹，可删除重建。损坏/写冲突/路径保护会提示，配置和模型仍可用；坏缓存后一次成功选择或发现可重建。不要为人工测试破坏真实配置、凭据或研究Thread；采用独立`--config`文件。问答/工具结果没有新增跨重启保存。

profile文件思考可写`{"mode":"off"}`、`{"mode":"service_default"}`或`{"mode":"enabled","effort":"high"}`，省略仍关闭。DeepSeek实际low/high/max与端点获取来源可见；MiMo仅启停，自定义必须明确方言和effort声明。日常选择不改文件思考或启动默认；思考正文目前用于保存与回传，未独立展示。SDK/自定义实际模式和协议由F3身份核实。

## 2026-10-09 Chat思考技术样本

MiMo Token Plan共3次短生成请求、9.07秒：SDK开启思考的工具往返，以及同方言自定义Chat恢复后续问通过；工具助手的思考状态已持久保存。测试使用隔离会话，用户配置字节保持不变，未修改原凭据或会话。没有MiMo API请求，也没有追加严格391质量样本。DeepSeek测试未取得可用凭据，因此没有发出/models查询；能力来源保留官方声明，不宣称真实元数据获取或DeepSeek生成验收。这些样本不替代终端交互与满窗口质量验收。

## 清理与准备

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

日常用户级配置若需要默认本地模型，可在`/configure`的接入模型目录按`s`，或把`models.default_profile`改为`strata`。独立文件始终传`--config`；测试可始终传`--profile`，无需覆盖日常默认选择。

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

先完成一个Turn，记下当前模型和草稿，再按F4打开菜单（或提交`/models`、`/model`），方向键选模型，必要时再选思考，Enter直接使用、Esc逐级返回；F4适合保留已经输入的多行草稿。列表可滚动；模型身份与协议也可在F3查看。缺少凭据的选项会说明原因，确认不会改变当前选择；同一profile且运行配置未变是no-op，配置变化则在选择器Enter明确应用，不另弹普通确认。

选择新添加的DeepSeek或MiMo模型；在表单录入本机凭据，或在本次PowerShell进程设置所选环境变量。环境文件不由应用加载。不将密钥粘贴到聊天/日志；仅none认证的本地测试无需凭据。

确认F3中的新身份与后续工具事件；再次按F4选择`strata`，继续问答，确认主推理和自动压缩一并回到本地。选择在当前进程保留，切换会话不重置；重启按--profile→显式默认→最后有效工作模型。活动Turn内不可切换，先Esc取消并等空闲。显式`tui`命令不提供热切换，日常无子命令的托管入口支持菜单；显式入口改用--profile重启。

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
