# 桌面输入投递、本地命令与独立压缩

范围：GUI 对齐当前 TUI 的输入身份和本地命令边界；不修改模型、权限或历史存储，不把 GUI 的草稿副本视为 Rust 持久输入。

## 当前实现

- `composer-delivery.ts` 保存待确认输入，按连接和输入 ID 接收记录事实；接纳返回前就可收到事实。请求失败/终态与异步接纳交错时等待接纳结果后再作恢复决定。新一轮草稿编辑及相同文本不被旧操作清空。
- 普通 Queue 在取消、失败或显式停止后按原序放回所属草稿。普通 Steer 仅在实际 `cancelled` 且未记录时作一次新 Start，Queue 不混入；已经确认的输入不再补发。超过文本/技能引用容量时留下尚未恢复的副本，不裁剪数据。
- 重启未确认副本恢复为草稿并提示核对历史，不宣称肯定未发，也不自动重放。此版本不在重启时主动扫描日志匹配未决 ID。
- `/compact` 通过新类型化命令使用既有 `TurnRequest::Compact`；不发送 `/compact` 文本、不创建用户消息。已排队压缩在真实任务开始后出队，取消时剩余压缩动作仍可显式执行。与 TUI 的一个明确差异：TUI 压缩失败会暂停普通 Queue，本次按用户批准的“Queue 取消/失败回草稿”将普通输入恢复，压缩动作不转正文。
- 候选支持现有桌面面板的命令及别名。`/skills` 打开真实技能面板，终端的数字编号子命令不伪装成桌面能力；未知命令保持草稿并反馈。空格前缀、多行、路径不会被吞成本地命令。

## 可复验入口与本轮结果

- `desktop/test/composer-delivery.test.ts`：接纳/记录先后、相同文本不同 ID、其他会话隔离、后续输入、技能偏移、重启不重放、Queue/Steer 分离、一次性补救、长文本和技能数上限、slash 词法。随 `npm run test:shell` 执行。
- `tests/app_server_stdio.rs::manual_compact_is_a_distinct_task_without_a_synthetic_user_message`：真实 Rust 子进程，空会话拒绝、已有对话独立压缩、真实有序事件、只有原用户输入，合成回环请求不含 `/compact`。本轮整个 stdio 组 9/9 通过。
- `desktop/test/e2e/settings-preferences-dev.mjs`：真实 Mac Electron + 本分支 Rust + 隔离用户目录/合成 HTTP 模型，正常 Steer/Queue 顺序、Stop 精确恢复且零 Queue 重放、未记录 Steer 取消后只补一次、未知命令不发出、压缩不新增用户消息、文本→压缩→文本排队顺序、关闭重开设置/草稿、原权限和归档路径。可通过 `CBA_QA_TMPDIR=... node desktop/test/e2e/settings-preferences-dev.mjs --cli <当前 Rust> --artifacts <目录>` 复验。
- `desktop/src/renderer/browser-check.mjs` 的假后端同步补齐真实 `input_id` 回执和单调回合编号，再验证停止/拒绝后的草稿。同步取消终态揭示并修复了 Stop 按钮在 click 默认动作前变回 Submit 导致误发恢复草稿的竞态：停止先阻止该次点击的默认动作，不能靠后端延迟规避。填充前等待已产生的 UI 提交，不拿旧回合或缺失 ID 的夹具伪造生产事实。

本轮未使用真实厂商/账户、未操作用户现有会话；未测 Windows 原生桌面或系统输入法窗口。Mac 输入法检查是 Chromium 可信 composition/按键事件，不等同真实输入法面板。跨端写者、系统权限和底层压缩质量仍沿用原能力边界。
