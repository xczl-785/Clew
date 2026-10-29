# Ctrl+V 按键流粘贴修复

## 后续实机验收：失败

用户在 CBA 中 Ctrl+V：已有草稿与粘贴首行发出，其余留在草稿；右键粘贴完整留在编辑框。随后用户在 Codex 中复现同样现象。此前自动化通过只覆盖已列出的理想按键序列，不能代表实机修复成功。

新增原文复现 `paste_burst_short_chinese_first_line_does_not_submit`：以每字符 1ms 输入“两部分都处理好了：”再 Enter，实际返回 Submit。中文走立即插入路径，退抓判断要求此前快速字符包含空白或至少 16 字；本例均不满足，Enter 时没有活跃缓冲或抑制窗口。固定 Codex 源码的 Enter 路径也存在此组合。该复现不需要渲染慢或终端停顿的假设，但没有据此排除其他时序问题。

Codex 在 Tab 路径已有针对短非 ASCII 前缀的 `direct_insert_newline_should_insert` 判断，可供局部修复参考；它仍是启发式机制。Codex 的长粘贴占位符属于接收后的显示层，与输入边界识别是两回事。

OpenCode 当前源码提供剪贴板整段读取与 `onPaste` 入口，再将多行文本显示为 `[Pasted ~N lines]`；OpenTUI 输入解析器识别 bracketed paste 开始/结束标记，跨数据块收集正文。源码对照不等于已确认用户安装版本走哪一入口，也不等于 CBA 已具备对应 Windows 传输能力。

参考：[OpenCode prompt](https://github.com/anomalyco/opencode/blob/dev/packages/tui/src/component/prompt/index.tsx)、[OpenTUI stdin parser](https://github.com/anomalyco/opentui/blob/main/packages/core/src/lib/stdin-parser.ts)。当前仅定位与保留回归证据，未新增生产修复或重新安装。

## 首轮实现与验证记录

以下为首轮记录；用户失败反馈后的补齐见文末，不用首轮测试计数代替后续验收。

用户报告 Ctrl+V 先提交已有草稿，再将多行内容分批提交。源码对照表明：CBA 已支持显式 Paste，但 Windows 终端可能将粘贴交付为普通字符/Enter，原处理直接把 Enter 解释为提交。未捕获用户原终端的原始事件流；自动化测试已复现对应机制。

采用 OpenAI Codex `59cd242d5ea7464c8450b9f50a802ffdba0a7407` 的 `codex-rs/tui/src/bottom_pane/paste_burst.rs` 状态机，保留来源、Apache-2.0 LICENSE 和 NOTICE。识别层先于本地命令、Skills 补全和提交；编辑层负责文字操作；交付层仍决定普通提交、Steer 和 Queue。没有新增 Codex 运行时依赖或修改权限/MXC。

首个 ASCII 字符短暂缓冲，连续快速输入形成粘贴；中文输入保持即时反馈，必要时按安全边界回收已插入字符。定时轮询释放缓冲；光标、视图、显式粘贴及修改键处理前结束旧窗口。

固有边界：没有前置字符或活跃识别窗口的首个 Enter 无法与普通发送区分；为保留正常发送，不引入任意延迟提交策略。时间取 UI 消费事件的时刻，与参考实现一致，队列积压可能压缩间隔并影响分类。用户真实终端 Ctrl+V 体验需独立复验，不能以合成事件测试代替。

验证：修复前已有草稿 + 快速 `a,b,Enter` 在第三事件错误返回 Submit；修复后对应测试通过。最终 `cargo test --locked --offline -p codebase-agent --bin codebase-agent tui:: --quiet` 为 359 通过、0 失败、9 忽略，格式和差异检查通过。覆盖单字符定时释放、正常 Enter、运行中 Enter/Tab、中文混合、显式 Paste、光标/视图/取消，以及无上下文首 Enter 边界。

轻量复核发现定时释放后后台 Esc 路由陈旧，现通过独立路由更新解决，不额外确认未消费的终端事件；异步回归覆盖这一点。`scripts/dev-install.ps1 -NoPathUpdate` 构建并更新默认程序和 helper。真实终端 Ctrl+V 仍待用户重启后复验。

## 第二轮：明确粘贴传输与兼容回退

用户批准落地并推送。选择复用 crossterm 上游 [PR #1030](https://github.com/crossterm-rs/crossterm/pull/1030) 的 Windows VT hybrid 实现，固定 `eitsupi/crossterm@94ed7154e35d24a2f643c61760e1eb05b8ca9e63`，通过 Cargo patch 让 CBA 与 ratatui 使用同一依赖。该 PR 尚未合并；不是升级到已发布修复版。MIT 许可由依赖保留，未复制或自研解析器。后续正式上游版本具备等价行为且通过同样测试后移除 patch。

三层职责：依赖负责粘贴开始/结束标记、跨批次正文收集与 Windows 模式恢复；应用实际收到 Ctrl+V/Ctrl+Shift+V 键时复用现有剪贴板请求，防止迟到结果或重复请求误插入；编辑器继续插入完整正文，不新增折叠显示。终端已经提供 Paste 时不读取系统剪贴板。纯按键流回退恢复 Codex 已有 `direct_insert_newline_should_insert`，补上短中文后紧接 Enter/Tab 的漏判，不调大阈值。

初始化失败清理经过独立复核：只有 Unsupported 可继续兼容回退，其他错误尝试配对关闭后终止；退出时粘贴关闭错误不再忽略，仍尝试鼠标、屏幕和 raw-mode 清理。依赖没有保证启用后所有 I/O 失败都能自动恢复，不能把普通退出测试推广为终端断开恢复保证。

验证：TUI 定向 364 通过、0 失败、9 忽略，短中文原红灯去掉 ignore 后转绿；新增明确 Ctrl+V、首换行、多行中文、选区替换、在途去重、迟到结果不覆盖和显式 Paste 防重复用例。`examples/windows_paste_probe.rs` 在真实 Windows ConPTY 下验证两个完整 Paste，其中一个正文跨 250ms 停顿仍未拆分；另含首换行。随后 `x`、Enter、Left、鼠标按下/释放、Esc、Ctrl+C、滚轮均正确。控制台输入模式 `503 → 1016 → 503`，三项清理成功；释放事件按应用规则忽略。证据保存在本地 `local/paste-conpty-1793266987073097800/report.json`；驱动脚本为本地 `local/run_paste_conpty.py`，未访问模型服务或真实工作区文件。

已知限制：未结束的 bracketed paste 在此上游解析器中没有大小上限或超时，后续按键（含 Esc）会继续成为正文，不能承诺 Esc 解救坏协议流；完整开启标记之前的分批仍有 Esc/Alt 歧义。非支持终端的按键流回退仍是启发式。用户实际 Windows Terminal 的 Ctrl+V、中文 IME、拖选与窗口缩放体验仍待重启后验收；ConPTY 协议注入不是操作系统剪贴板快捷键的人工实测。

最终 `cargo test --locked --offline --all-targets --quiet`：1046 通过、0 失败、25 忽略。首次整体运行因默认日志目录不可写导致 3 个 CLI 断言失败，设置工作区内隔离 LOCALAPPDATA 后全量通过；没有为绕过断言修改产品或测试。格式、diff 检查通过。锁文件仅切换 crossterm 来源并移除其不再需要的文档依赖，保留其他既有 Windows 依赖选择。

`scripts/dev-install.ps1 -NoPathUpdate` 已成功构建并安装默认程序及 helper。用户需重启旧进程后验收；本轮技术交付不能替代实际终端确认。
