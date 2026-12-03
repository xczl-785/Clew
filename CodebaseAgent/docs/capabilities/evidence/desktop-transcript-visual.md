# 桌面对话正文：Codex 对照与复验

## 参考来源与约束

这是桌面会话正文的展示校正，不涉及侧栏、标题操作、原生输入框、程序集、TUI、存储或执行权限。采用能看见的版式与用户确认过的生命周期，不以别的产品入口或同名功能替代桌面证据。

| 界面状态 | 可见参考和实际观察 | 在 CBA 的落点 |
| --- | --- | --- |
| 正在工作 | OpenAI [Codex-maxxing，第 9 页](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=9) 的桌面实图：用户文字在右侧气泡、工作区与回复区左侧对齐；状态、分隔线、工作概括用低对比度；自然语言进度像正文，不是一张再展开的卡。 | 工作过程在进行中默认可见，评论直接显示；项目和原输入框边界不变。展开命令才显示参数、输出和必要回执。 |
| 完成、展开与成功耗时 | OpenAI [第 24 页](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=24) 的实图：“Worked for …”是正文上方一个低强调的折叠行，有短箭头和横向分隔；最终回答仍是单独正文。用户观察到自动折叠；[原生 Mac 26.1117.41037 的实际报告](https://github.com/openai/codex/issues/64421)独立证实默认折叠。 | 常规完成过程默认收起；只用已记录的耗时。Markdown 最终回复及用户消息不进折叠，旧数据无耗时不估算。 |
| 后续消息、更改、例外 | [原生 Mac 后续消息被折叠的报告](https://github.com/openai/codex/issues/59718)、[更改被折叠的报告](https://github.com/openai/codex/issues/64421)都描述了不应复制的行为；[原生 Desktop 命令行的报告](https://github.com/openai/codex/issues/51933)证明命令细节单独有展开行为，不证明当前准确样式。 | 保留后续消息时序、已核实的更改入口、等待/失败及主动审批单独可见。遵守桌面原有范围和动作，不用折叠间接改变审批。 |

不把 [Zed 讨论内的 Codex IDE 截图](https://github.com/zed-industries/zed/discussions/58314)或其他复刻项目视为桌面实图；没有当前安装的原生 Codex 执行和 Windows 同态截图，不能证明每个状态的原生像素差或焦点行为。本次也不移植已制作软件的私有代码。

## CBA 原生桌面同态记录

Mac Electron 从同源开发入口运行，Rust 使用锁定依赖构建。可写目录、会话、假模型均为本地隔离夹具。图为 CBA 实际渲染，测试只替换本地目录选择器的返回和模型服务，不替换执行、审批、存储或渲染桥。

| 同状态对照 | 基线 f09a2c2 | 本轮 |
| --- | --- | --- |
| 1180×800，亮色，两个真实读文件调用已执行，本轮未结束 | [重复标题与错误的红色成功样式](desktop-transcript-visual/before-01-live-wide-light.png) | [明文进度与中性工具状态](desktop-transcript-visual/after-01-live-wide-light.png) |
| 1180×800，亮色，本轮已完成 | [工作组仍展开、耗时在回答下面](desktop-transcript-visual/before-02-completed-wide-light.png) | [耗时与动作数量收在一行，最终回复留在外面](desktop-transcript-visual/after-02-completed-wide-light.png) |
| 680×800，暗色 |  | [收起](desktop-transcript-visual/after-03-completed-narrow-dark.png) · [手动展开原细节](desktop-transcript-visual/after-04-expanded-verified-detail-narrow-dark.png) |
| 1180×800，真实等待本机权限决定 |  | [审批仍是独立操作](desktop-transcript-visual/after-05-pending-approval-wide-light.png) |

- `desktop-transcript-check.mjs`：真实模型协议流中的阶段回复、工具调用与实际结果；成功切换成默认折叠；键盘打开且保留焦点；重启由真实持久会话恢复为单一耗时摘要；最终回复的 Markdown、窄窗无横溢；实际批准的补丁写入指定夹具，实际拒绝未写入，二者都不会藏在完成工作组内。
- `desktop-experience-check.mjs`：已加载工具标题可查找并露出所属外层，参数/输出仍排除；当前会话边界、向前分页、滚读与尾部跟随、审批数据、用量重读，均以 Mac 原生 Electron＋Rust 通过。原生设置未重置。
- 真实构建的 renderer 在受控 Chromium 中另验证：手动折叠/打开在运行事件后保持；插话在两个工作段之间独立显示；无工具时只有真实单次耗时；失败及停止状态不进工作段，也不显示成功耗时。
- 定向 Rust 历史投影 5 项、renderer 活动/会话 21 项、桌面宿主 34 项通过。历史投影仅从已持久的开始/结束边界给最终回复附上既有轮身份，不从相邻内容猜关联；没有修改存储和执行。
- 本轮未测 Windows 原生窗口、真实模型或原生 Codex 同版本逐状态对照，不等同像素一致。

## 后续验收：一轮一个摘要与真实状态

- 在隔离 Mac Electron＋Rust 走过实际阶段：模型开始采样，触发测试配置 5 秒等待提示，返回工具后提示即时退场，审批不被折叠，下一次采样恢复「正在思考」，最终回复后无旧状态。四个真实工具（成功、失败、成功、审批后拒绝）分片显示，但始终只有一个轮摘要；折叠后错误仍原位可见，查找后续工具标题展开同一摘要，不展开私密参数。
- Mac 实窗两条同内容的插话分别显示本地等待气泡；切去其他会话不可见，切回后保留；记录回执回来后保留两个不同 ID 的原位置，不串会话。用受控 Chromium 将第二条的记录回执提前到命令接纳前，只确认第二条，第一条等其自己的回执；拒绝保留草稿，不造已记录消息。
- 一轮摘要从同一份已加载历史与实时事实投影，纯单测覆盖同一真实轮跨两个来源、相邻不同轮、未知轮界和可见窗口切片。没有变更 Rust、协议、等待阈值、投递、恢复或权限。Windows 原生未验证。

## 子代理反馈展示复验

- Rust 桌面历史投影以持久 `CollaborationMessage` 的 `Message`／`Result` 类型作为来源，只有真实 Result 且符合运行时结构才出现完成、失败或停止。旧数据格式无法识别时按普通文本展开。保持既有历史字段显示上限，不改原始日志、TUI、子代理权限或投递时机。
- Mac 原生 Electron 的 `desktop-subagent-feedback-check.mjs` 从隔离本地模型执行真实 `spawn_agent`、`send_message`、结果投递和故意失败的读取。确认释放／重读、重启和只读归档时默认折叠；键盘展开原有 Markdown，远程图片和原始 HTML 不自动加载，伪装成子代理消息的普通用户／助手文字和失败的读取仍原位置可见。宽亮窗与窄暗窗截图来自该入口。正在执行的桌面流没有单独的协作消息回执，本次不新增实时推送；Windows 原生和真实外部模型未测。

## 工程复验入口

在 `CodebaseAgent` 运行 `cargo test --locked --bin codebase-agent app_server::activity::`。在 `desktop` 运行 `npm run typecheck && npm run sidecar && npm run build` 后，以绝对路径将 `CBA_QA_TMPDIR` 指向已有的独立临时目录，执行 `node test/e2e/desktop-transcript-check.mjs`（可选 `CBA_RENDERER_OUTPUT` 指定截图目录）；另以同一隔离目录运行 `node test/e2e/desktop-experience-check.mjs`。受控 Chromium 补充状态检查入口为 `node src/renderer/activity-check.mjs`，如本地非 Playwright 自带浏览器可设 `CHROME_BIN`。

子代理反馈用同一原生桌面构建及隔离目录执行 `node test/e2e/desktop-subagent-feedback-check.mjs`，Rust 定向检查为 `cargo test --locked --bin codebase-agent desktop_data::subagent_feedback_tests`。
