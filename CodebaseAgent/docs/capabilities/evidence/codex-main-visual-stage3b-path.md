# CBA 主界面视觉对齐 3B：同名项目路径候选

[界面规划](../../practice/cba-desktop-codex-visual-plan.md) B8，[OpenAI 早期候选局部图](https://learn.chatgpt.com/images/codex/app/skill-selector-dark.webp)仅证明名称、弱元数据和当前候选层次；不是当前 Mac 的文件候选同态界面。这里在现有 CBA 文件候选内将真实文件名／目录名排到第一行，项目内相对父目录放次一层；根目录项仍一行。没有把官方图片中的技能、触发符或提权复制到 CBA。

实际 Mac Dev Electron 45.5 与同一个真实 Rust，使用隔离项目、回环模拟模型和两个同名文件。B8 从 `4732b59` 精确前后叠加两文件作对照，之后接在不相交的会话标题呈现提交之上。每版各 4 项行为/4 图，以下为代表。不是 Windows、真实用户文件或商业模型验证。

| 状态 | 前后截图 |
| --- | --- |
| 1200×800 亮色，同文件名清楚显出 `client/`、`server/` 路径，根文件仍单行 | [旧](codex-main-visual-stage3b-path/before-01-wide-light-same-basename.png) · [新](codex-main-visual-stage3b-path/after-01-wide-light-same-basename.png) |
| 680×700 深色，已有键盘活动行在候选列表内滚动 | [旧](codex-main-visual-stage3b-path/before-02-narrow-dark-same-basename-keyboard.png) · [新](codex-main-visual-stage3b-path/after-02-narrow-dark-same-basename-keyboard.png) |
| 只有明确按原 F9 才包含忽略项 | [新](codex-main-visual-stage3b-path/after-03-narrow-dark-explicit-ignored.png) |

宽窗的两个测试父路径折 2 行、窄窗折 3 行，保留区分信息与完整辅助名称；从列表第一项用键盘移到实际最后一项仍完整滚入，引用区不覆盖模型、送出或上下文环。原生窗口和 textarea 真聚焦时，可信 Enter/Tab 被候选消费，插入完整相对路径、含空格时原有引号保持，前后草稿字节不动，未多发送一条消息。F9 手动、Esc 关闭和重新打开复位保持；配置和仓库都未写。技能、`@` 查询、工具权限、目录读取和引用语义不改；引用仍不是上传或自动打开文件。
