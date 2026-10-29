# Ctrl+V 按键流粘贴修复

用户报告 Ctrl+V 先提交已有草稿，再将多行内容分批提交。源码对照表明：CBA 已支持显式 Paste，但 Windows 终端可能将粘贴交付为普通字符/Enter，原处理直接把 Enter 解释为提交。未捕获用户原终端的原始事件流；自动化测试已复现对应机制。

采用 OpenAI Codex `59cd242d5ea7464c8450b9f50a802ffdba0a7407` 的 `codex-rs/tui/src/bottom_pane/paste_burst.rs` 状态机，保留来源、Apache-2.0 LICENSE 和 NOTICE。识别层先于本地命令、Skills 补全和提交；编辑层负责文字操作；交付层仍决定普通提交、Steer 和 Queue。没有新增 Codex 运行时依赖或修改权限/MXC。

首个 ASCII 字符短暂缓冲，连续快速输入形成粘贴；中文输入保持即时反馈，必要时按安全边界回收已插入字符。定时轮询释放缓冲；光标、视图、显式粘贴及修改键处理前结束旧窗口。

固有边界：没有前置字符或活跃识别窗口的首个 Enter 无法与普通发送区分；为保留正常发送，不引入任意延迟提交策略。时间取 UI 消费事件的时刻，与参考实现一致，队列积压可能压缩间隔并影响分类。用户真实终端 Ctrl+V 体验需独立复验，不能以合成事件测试代替。

验证：修复前已有草稿 + 快速 `a,b,Enter` 在第三事件错误返回 Submit；修复后对应测试通过。最终 `cargo test --locked --offline -p codebase-agent --bin codebase-agent tui:: --quiet` 为 359 通过、0 失败、9 忽略，格式和差异检查通过。覆盖单字符定时释放、正常 Enter、运行中 Enter/Tab、中文混合、显式 Paste、光标/视图/取消，以及无上下文首 Enter 边界。

轻量复核发现定时释放后后台 Esc 路由陈旧，现通过独立路由更新解决，不额外确认未消费的终端事件；异步回归覆盖这一点。`scripts/dev-install.ps1 -NoPathUpdate` 构建并更新默认程序和 helper。真实终端 Ctrl+V 仍待用户重启后复验。
