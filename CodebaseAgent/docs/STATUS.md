# Current Status

本文记录当前交付状态、下一动作和开放的验收义务。行为看[契约入口](contracts/BEHAVIOR_CONTRACT.md)，能力看[能力索引](capabilities/README.md)，阶段来源和验证经过见[归档](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| 主线 | `master` 是主线。 |
| 下一动作 | 集中试用主线本批 4 项新功能（源码跳行、TUI 长历史布局、小窗口模型续接、桌面图片附件/历史查看），及已合主的右侧工作区 V1/V2/V3 与窄窗自动收起。工作区内容呈现专项按最新验收约定复验；浏览器历史前后退、持续指针和暂停旧 fix 不自动启动。 [V1](capabilities/evidence/desktop-workspace-lifecycle.md) · [V2](capabilities/evidence/desktop-workspace-external-file.md) · [V3](capabilities/evidence/desktop-browser-v3.md) |
| 交付约束 | 桌面独立安装，使用同源 Rust 和共享配置/历史。不同会话可并行，同一 Thread 保持单写者。不因验证重启用户现有应用。 [桌面契约](contracts/DESKTOP_CONTRACT.md) |
| 请求前缀专项 | 阶段 0–4：项目规则在新轮生效，规则正文不另写盘；Native/固定分派保留输入增量，旧直声明路由在真实 MCP schema 变化时更新顶层基线。Mac 五路回环及真实父子通过；Windows 与真实服务缓存指标待验。[证据](practice/request-prefix-integrity.md) |
| 右侧内容呈现专项（独立 feature） | 已确认本机单文件真实网页展示、无需服务或重复选择，Agent 自由使用有权工具。第 1–3 段已完成：验证源任务和真实标签状态；既有读取权限的本机 HTML 在右栏呈现，与同路径源码分离；后台保当前页、显式重读仍沿原 ID。同地址纯复用不耗新导航额度，加载中也能回读同一实例。Mac 同版 Electron/Rust 实测网页、源码和真实差异、1.4 MB、拒读隔离、回执、网页刷新/截图/Stop；Windows 与用户实际文件待验。[渐进计划](practice/right-workspace-presentation-plan.md) · [验收约定](contracts/DESKTOP_CONTRACT.md#右侧工作区展现分段验收约定) |
| 桌面渲染职责收束 | 集中图片准备与回收、右栏展示结果读回；保留原窗口级会话、投递顺序、标签及权限所有者。不改变用户入口。Mac 基线/改后同版实测图片草稿和历史、窄/宽右栏及设置遮挡、会话切换、排队插话与运行；Windows 未测。[归属](architecture/desktop.md) |
| 工具执行生命周期专项（独立 feature） | Mac 无窗口：正在运行的已确认续接命令不会阻断读改验证；默认 Step 无固定数字或父子共享小池，显式配置兼容。真实 Seatbelt、合成回环、STDIO 与回执验收通过；未合主，Windows/GUI/真实模型待验。[证据](capabilities/evidence/tool-execution-lifecycle.md) |
| 验证边界 | 构建、夹具、原生平台、真实模型和用户体验分别记证据。新主题由用户选定后进入实施。 |
| Windows 打包（2026-12-04） | 修正公共代码使用的 `unicode-normalization` 被限定在 macOS 的依赖声明。根目录打包脚本保留已有 HTTP(S) 代理，缺省使用本机 7890；配置及缓存说明见[桌面源码入口](../desktop/README.md#从源码运行)。Windows x64 实跑根脚本，`npm ci`、Electron 缓存复用、Rust/前端构建及 NSIS 安装包生成通过；`cargo check --locked -p codebase-agent --all-targets`、桌面 typecheck 通过。尚未运行安装向导或验收新包 GUI。 |

## 待验收与复验

| 主题 | 已有证据与下一项检查 |
| --- | --- |
| 模型目录统一与 Vertex 接入 | 独立 `fix/wip`：桌面服务接入/编辑改为模态弹窗、移除保存/刷新多余确认与「查看模型」链路；Desktop/TUI 统一支持保存后自动刷新与 24h TTL 静默刷新，修正官方 `glm_sdk` 目录源标注；Vertex ADC 解除 6 条静态白名单截断，Vertex API Key 改为无密钥在线拉取 `models.dev` 动态目录；修复模型设置回调清空输入框当前模型与思考等级的问题。Rust 单测、全目标编译与桌面壳/模型单测已过；真实 Google Cloud ADC、真实 `models.dev` 拉取及 Windows GUI 实机交互待验。[分阶段计划](practice/model-catalog-and-vertex-fix-plan.md) |
| 编辑已发送输入 | GUI 行内编辑最后已提交输入（含纯图、插话），以及已结束轮最终答复旁直接分叉；TUI 支持 `/edit`/Alt+↑。真实 Mac Electron/PTY、回环模型与重启回执已验，Windows 待验。[入口与证据](capabilities/evidence/edit-sent-input.md) |
| 正式会话分叉 | GUI 会话菜单与 TUI `/fork` 使用同一持久边界，在原项目从最近或指定的已结束轮创建独立会话；不复制当前执行、权限或文件，不触发模型。Mac Electron/Rust 和终端回归；Windows 待验。[入口与证据](capabilities/evidence/conversation-fork.md) |
| 07a：工作区外任务的工具目标 | 留在原会话时，读搜工具与补丁可逐次指定 `cwd`，缺省仍原工作区。Mac 真 STDIO／原生沙箱受控模型完成 B 查找、读取、补丁及测试；拒绝 B 写权时两边不误写。Windows 原生与真实模型自主选择待验。[方案与验收](practice/explicit-tool-target-plan.md) |
| 05：后台命令闭环 | 原有读与短观察保留；显式等终态、宿主更新原活动卡，忙时合并至下一普通 Step、正常空闲时原会话接续。Mac 原生命令、STDIO 请求计数、TUI PTY 和隔离桌面渲染定向验证；Windows 原生与真实模型待验。[契约](contracts/PERMISSION_EXECUTION_CONTRACT.md#工具入口) · [桌面边界](contracts/DESKTOP_CONTRACT.md#后台命令活动) |
| 07b：按命令 ID 回看输出 | 同一命令可独立看尾/按字节复读，增量游标及退出不变；单流最多保留 64 KiB，旧范围及过期明确反馈。Mac 无窗口受管 STDIO，Windows 和真实模型待验。[方案](practice/command-output-inspection-plan.md) |
| OPT-09：补丁回执 | 普通模型回执保留实际路径、状态和失败，单次与本轮净差异不自动回传；原审阅事实及显式本轮查询不变。Mac 定向 STDIO 冷热和无窗桌面渲染通过，真 Windows / 真供应商未验。[方案与证据](practice/compact-patch-receipt-plan.md) |
| OPT-06：子 Agent 闭环 | 区分运行位、驻留与关闭；仅安全空闲子方可卸载，同 ID 显式冷回；续派独立任务范围和接收/记录/采样证据。Mac 本机回环及原生命令/写权限定向验收，Windows 和真实服务未验。[渐进方案与证据](practice/subagent-lifecycle-plan.md) |
| 待发消息转为插话 | 单条明确转换、原队列身份与回执、未知对账；Mac 同源 Electron/Rust 已分开核对真实用户路径与投递事实，Windows 待验。[入口与证据](capabilities/evidence/desktop-queued-steer.md) |
| 图片能力解析 | 独立 feature 以Models.dev OpenAI API 服务条目的全量相关字段离线快照取代用户图/MCP 图的三型号条件；Pending 与真实已准备 snapshot 分离，未知/代理/SIWC 不开放。Mac 合成图片、历史和原生 Guest 真实 typed PNG 路径已核，Windows/真实模型待验。[来源、规则与验证](practice/image-capability-resolution.md) |
| 输入候选字体 | `/`、`@`、`$` 共享排版局部统一；同态 Mac Electron 前后复验通过，Windows 字体与显示缩放待实机。[测量与入口](capabilities/evidence/desktop-composer-pickers.md#候选字号字重与说明层级) |
| 工作模型选择器 | 独立 `fix/cba-model-picker-disconnected`：不可用候选不再出现在下拉；保留原选中失效提示和历史。本地准备失败与真实服务拒绝分开。Mac 隔离 Electron/Rust 已验，Windows账号实机仍待验。[来源与验证](capabilities/evidence/desktop-model-picker-availability.md) |
| 运行状态可见性 | 思考、等待、重试、压缩等移到对话末尾，滚读时不抢滚动；仅真实压缩检查点随历史保留，工具/审批不另画重复提示。Mac 同源 Electron/Rust 已验，Windows 待试。[可见与恢复证据](capabilities/evidence/desktop-runtime-status.md#后续实时阶段回到会话末尾) · [普通通知超时](capabilities/evidence/desktop-toast-lifetime.md) |
| 本批主线待试 | 桌面按明确行号跳源码、TUI 长历史布局、小窗口模型续接（需先以原大模型完成至少一个普通轮再切小）、桌面图片附件/历史查看供集中试用。逐项证据：[源码跳行](capabilities/evidence/desktop-workspace-files.md)、[长历史](guides/tui-performance.md)、[模型续接](capabilities/evidence/model-services.md)（[边界](capabilities/model-services.md#切换到更小窗口的首轮压缩)）、[图片](capabilities/evidence/desktop-user-images.md)。未把本机合成回归替代用户体验、真实模型或其他平台验收。 |
| 普通桌面任务的本机预览 | Agent 可直接打开和操作合规回环开发页，无需原消息点名地址或端口；公开页到本机的限制、来源会话、Stop 和本机截图的额外条件不变。Mac 同源 Electron/Rust 已验；Windows 和真实模型自主选择待验。[入口与证据](capabilities/evidence/desktop-browser-agent-control.md#普通开发任务使用本机预览) |
| 外部文件授权直开 | 桌面手动任务可按既有读取权限直接展示工作区外精确文件；Mac 原生 HTML/日志/PNG、拒读及隔离已验，Windows 原生待验。[入口与证据](capabilities/evidence/desktop-workspace-external-file.md) |
| 右侧工作区 V1/V2/V3 | 标签闭环、外部只读文件预览、浏览器刷新与 Guest 可视区截图及窄窗自动收起已合主，Windows 待集中复验。 [V1](capabilities/evidence/desktop-workspace-lifecycle.md) · [V2](capabilities/evidence/desktop-workspace-external-file.md) · [V3](capabilities/evidence/desktop-browser-v3.md) |

## 延期和历史入口

- [Deferred](DEFERRED.md) 和 [Skills Deferred](SKILLS_DEFERRED.md) 记录延期范围及重开条件。
- [已收口事项](archive/closed/README.md) 记录用户确认和各专题验收边界。 [治理前状态快照](archive/2026-12-02-status-snapshot.md) 保留此前分批交付、安装和测试经过。
- [实践计划](PRACTICE_PLAN.md) 记录学习来源及各专题实施顺序。
