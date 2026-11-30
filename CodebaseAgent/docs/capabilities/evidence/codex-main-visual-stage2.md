# CBA 主界面视觉对齐 2：正文、输入和正在工作

这是[主界面规划](../../practice/cba-desktop-codex-visual-plan.md)的 A4、A5、B3、B4、B12，基线 `7bdf30f` 已含验收目录收到的侧栏与标题调整。只让现有内容的层次、密度、布局和样式更接近真实 Codex 界面，保留一处正文滚动所有者、底部同一输入卡、草稿、消息/工具语义及运行时流程。设置、Ariadne 模型、权限和右侧上下文圆环的机制、窗口原生标题不变。

## 可见参考和边界

| 场景 | 可见基准与采用范围 |
| --- | --- |
| 短用户输入和助手正文 | [OpenAI 官方白皮书第 24 页的真窗内嵌图](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=24)显示窄阅读列、用户小气泡靠右、助手无卡正文靠左。图在已有产物的场景，采用正文的信息轴与轻重，不凭它推全页像素，不增加内置网站或产物卡。 |
| 新会话与多行输入 | [OpenAI 8 月真实新会话稿图](https://pbs.twimg.com/amplify_video_thumb/2090555212516003840/img/hK7gxPmPyq4OeakM.jpg)与[对应官方更新](https://learn.chatgpt.com/docs/whats-new#august-17-21-2026)。一张轻边输入卡，多行正文与底部两组工具。图有新会话图片附件和原版工作区标记，CBA 不借这两项能力，不把它用于断言已有会话的位置变化。 |
| 运行、工具和排队 | [OpenAI Academy 真实 Mac 录屏 13:18 与 13:47](https://academy.openai.com/public/clubs/champions-ecqup/videos/workflow-clip-streamline-team-engagement-with-codex-2026-07-09)。工作正文左对齐、次级工具活动跟在相应正文旁，运行时底部保留停止；待发内容单独在输入上方，不冒作已送出的聊天气泡。右侧浏览器是另一状态，不作为此次目标；不实现原版队列项转插话、输入预测或新权限。 |

运行中的辅助文字、待发、拒绝、工具失败在 CBA 仍有自己的真实数据源；不杜撰耗时、活动、失败与重试结果。用当前正文/代码字号验证窄窗，旧页、本地查找、正在选字、回到最新的所有权仍属于原界面，不因设计引入新的自动滚动位置。

## 同状态 Mac 验收

独立真 Dev Electron、同一 Rust sidecar 和隔离工作区／回环模拟模型；前后各 6 组、10 张，1200×800 浅色、680×700 深色及仅为流式阅读使用的 1200×620。保留代表图。Mac 内容区不包含 OS 装饰。实拍显示中文和真正消息模型，非 CSS 样板。

| 状态 | 代表图 |
| --- | --- |
| 已选项目，未发第一条；首发仅一处指引，输入仍在底部 | [旧](codex-main-visual-stage2/before-01-wide-light-fresh.png) · [新](codex-main-visual-stage2/after-01-wide-light-fresh.png) · [三行草稿](codex-main-visual-stage2/after-02-wide-light-three-line-input.png) |
| 同一阅读列里短答和真的长 Markdown，代码内可滚 | [旧](codex-main-visual-stage2/before-03-wide-light-long-markdown.png) · [新](codex-main-visual-stage2/after-03-wide-light-long-markdown.png) |
| 同一 Rust 回合有实际成功与失败工具，后续正文仍平铺 | [旧](codex-main-visual-stage2/before-04-wide-light-real-tool-success-and-failure.png) · [新](codex-main-visual-stage2/after-04-wide-light-real-tool-success-and-failure.png) |
| 真流式且向上阅读；运行中有未发草稿、另一条队列 | [选字和滚读](codex-main-visual-stage2/after-06-wide-light-stream-while-reading.png) · [旧](codex-main-visual-stage2/before-07-wide-light-running-with-queued-draft.png) · [新](codex-main-visual-stage2/after-07-wide-light-running-with-queued-draft.png) |
| 窄窗审阅同开，停止能操作且不自动发队列 | [旧](codex-main-visual-stage2/before-08-narrow-dark-running-review-and-queue.png) · [新](codex-main-visual-stage2/after-08-narrow-dark-running-review-and-queue.png) · [停止后原队列](codex-main-visual-stage2/after-09-narrow-dark-stopped-pending-retained.png) |

1200×800 规格下，新会话、三行草稿与有历史会话的输入卡都保持左 x336、右 x1096、底 y780；只向上增高，空白至三行 84→128 逻辑 px。真旧页追加后同一行位置 y68 未动；真 SSE 新段落抵达时，选中文字保持逐字一致，读区 `scrollTop` 在本候选前后均 259。停止保留当前多行草稿及未发队列，不混到其他对话。680 实测审阅旁的停止和待发控制可点、无正文外横滚。中文输入用 Chromium 可信组合事件覆盖，不代称系统候选窗测试。

另外在独立开发仓通过实际 `npm run dev` 入口复跑设置 S1（5 组）；同份真实 Electron 与 Rust 运行 `settings-preferences-dev`（8 组：三类发送键、中文合成、插话同轮／待发下一轮、配置与重启）、`desktop-experience-check`（5 组：实际审批并写合成文件、查看用量、搜索、继续滚读和返回最新）。类型、格式、31 项 Node、27 组隔离 renderer 回归通过。未连接实际账户、未开系统密钥或测试 Windows。
