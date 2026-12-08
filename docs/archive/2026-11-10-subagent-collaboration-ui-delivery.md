# Subagent 协作界面交付记录

## 目标与范围

依据用户通过的[精简版 H5](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/assets/subagent-collaboration/index.html)和[U1–U5 计划](subagent-collaboration-ui-plan.md)，实现当前主对话内的直接子方只读查看。当前阶段与待验收项只在[STATUS](../STATUS.md)维护。

入口为底部子方摘要整行（含 `▸`）、`/agents`、Ctrl+G。列表可搜索、选择和刷新；详情复用原生对话、工作过程与工具展示，完整任务、模型、ID、活动序号及错误诊断按需展开。Esc 从详情返回列表，再返回主方；Ctrl+G 和返回主方行直接返回。

## 设计到实现的映射

- `JsonlThreadStore` 发布只读提交水位，只有写入、flush、sync 成功才推进。`ThreadReadHandle` 不持写锁、不修复文件；展示投影来自真实记录，不追加虚构的 Interrupted 或 CallOutcomeUnknown。
- `Agent` 将只读句柄交给 `SubagentRuntime`，由父方绑定的 `CollaborationView` 提供类型化列表与详情。Catalog 负责 ID、路径、仓库和父关系校验；UI 不反解析模型工具 JSON，也不调用执行恢复入口。
- 驻留身份在异步读盘前后复验，离线转驻留或同 ID 更换 writer 时丢弃旧结果，最多重读一次；持续变化明确返回短暂读取失败。UI 保留具体诊断，模型工具沿用原错误码。
- 主方 `TuiState` 与执行 Future 保留原所有权；子方只有独立的展示、折叠、选择和阅读状态。刷新同一时刻最多一个后台作业，父 ID、子 ID 和代次阻止迟到结果覆盖当前视图。
- 未记录结果与真实未知结果分别展示；列表缺席不能推断已关闭。只有持久关闭事实才显示已关闭；读取失败保留最后快照并显示不可用。查看不消费邮箱、不占驻留名额、不加载模型或发送请求。

不增加直接输入、创建、派工、恢复执行、中断、关闭、多窗口控制或跨根会话后台运行。人工控制边界归[协作契约](../contracts/SUBAGENT_CONTRACT.md#界面与证据)，多窗口与后台生命周期仍是[独立延期专题](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#多窗口与切换对话时的-subagent-生命周期调研deferred)。

## 验证与安装

| 验证 | 本轮结果 |
| --- | --- |
| `cargo test --locked --lib --quiet -- --test-threads=1`，统一回归中的库目标 | 494通过，含8项只读存储焦点；覆盖写锁、水位、失败提交、半行、checkpoint及writer替换 |
| `cargo test --locked --bin codebase-agent --quiet -- --test-threads=1` | 最终767通过、0失败、21项默认忽略；含8项只读facade和16项协作交互测试 |
| 子方读取/创建/目录/生命周期/消息/恢复、协作输入、Steer、取消、手动及自动压缩 | 11组集成目标共70通过，使用本轮Cargo已生成的测试可执行文件逐组串行执行 |
| `export_collaboration_buffers --ignored` | 显式导出测试1通过；三语×40/100列×5种视图，共30份生产字符缓冲 |
| `cargo check --locked --tests --quiet`、`cargo fmt --all -- --check`、差异及文档链接检查 | 通过；变更文档的本地链接无缺失目标 |

原生字符缓冲经本机既有Chromium无头栅格化；[代表图及复现入口](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/assets/subagent-collaboration/native/README.md)保存列表、详情、窄屏信息和错误样例。独立复核发现并修正了键盘展开、返回/搜索导航、首次读失败身份、Ctrl+C前景归属及纯展示切换误增未读；最后限定跟进通过。子方未读现在按真实提交序号增长显示“新记录”，初次快照、信息/诊断开关和重排不计数。来源文案使用真实Thread/Session的中性标签，避免把父方触发错误称作子方。

首轮焦点失败来自测试样本缺失权限sidecar，按既有准备契约补全fixture；完整应用回归另暴露旧菜单断言未包含`/agents`，已更新并完成最终整组回归。没有为通过测试放宽生产校验。本记录不将H5原型58项浏览器检查重复计入正式Rust测试。

Windows标准入口 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dev-install.ps1 -NoPathUpdate` 构建安装成功。实际dev-install产物与 `C:\Users\Admin\.cargo\bin\codebase-agent.exe` 的SHA-256一致：

```text
de9cddd65cf038de873f4ac074ce09b421e65d4cc908ef754e77292855c0855e
```

产物来自 `target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`。本轮自动化证据采用持久水位/调度测试、前景按键与合成展示，并保留原执行select及审批优先级；这些证据不等同于真实TTY同时推进、所有系统剪贴板或真实审批并发组合的专项验证。用户随后按本专题范围确认完成，见下方收口。

## 试用路径与验收边界

1. 在主方已创建子方的对话中，运行中点击子方摘要或按 Ctrl+G，搜索名称或任务并打开子方。
2. 展开工作过程和工具结果，使用 PgUp/PgDn、Home/End 阅读长内容；用 I 查看完整信息，用 E 查看错误详情。返回后主方草稿、结构化引用及阅读位置应保留。
3. 查看期间让主方或子方完成，检查真实状态、新内容提示和返回主方后的结果；Esc 在协作视图中只返回，在主方普通运行界面仍取消任务。

上述路径保留供复测使用，不再作为本专题未完成门禁。自动化验证未调用真实模型或读取凭据，用户确认完成不扩大为所有平台、系统剪贴板或模型质量验收；主动压缩保留独立待体验状态。

## 试用反馈：零子方隐藏与命令入口

用户确认数量口径后，底部摘要在可列出的子方数量为0时隐藏并归还布局空间；任务完成进入Idle仍保留，未加载历史计入，已关闭项排除。该数量不等于活跃数量或驻留名额。

核实并验证运行中完整输入`/agents`按Enter可在Steer提交前本地打开列表，不发送给模型；运行中隐藏的是斜杠补全菜单。Ctrl+G与该命令均保留，数量为0时也能打开列表。协作焦点回归18通过、1项导出默认忽略，新增覆盖布局空间回收、Idle/Unloaded保留和运行中零子方命令；格式及差异检查通过，标准构建安装完成。此次安装与实际dev-install产物SHA-256一致：

```text
e16bf0969052dc4ebea481ca834ddcd4e6d998d530f3b38f0ae90b8ca98689fa
```

## 用户验收与收口

2026-11-10用户明确表示“这个deferred完成了”，要求整理文档并推送，本轮Subagent只读协作界面据此验收收口。接受范围包括已通过的H5到正式TUI的只读列表/详情、动态更新，以及后续零子方隐藏和运行中命令入口澄清；实现提交为`01862d0`、`401d147`。

数量口径已由用户确认：任务结束进入Idle不减少可查看子方数量，仍占驻留名额；关闭完成才从列表移除并释放名额，未加载历史可查看但不占名额。零子方隐藏摘要并收回空间，`/agents`与Ctrl+G仍可访问；完整`/agents`在运行中由本地解析，不发给模型。

原计划移入[Archive](subagent-collaboration-ui-plan.md)，完成项从Deferred待启动索引移除，现行规则由契约及能力文档维护。H5及原生字符缓冲保留设计和验证来源。没有逐项新增的人工专项证据不被写成已执行；多窗口、后台持续运行和人工控制界面不属于本次完成欠项。主动压缩、Skills延期及MCP安排保持独立，本次文档收口未重跑Cargo或构建安装。
