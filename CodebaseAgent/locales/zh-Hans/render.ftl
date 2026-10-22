render-role-submitting = { $role }（提交中）

render-role-submission-failed = { $role }（未交付 · 空闲时 Ctrl+U 取回）

render-role-audit = { $role }（未交付）

render-role-preview = { $role }（生成中 · 未交付）

render-terminal-small = Resize terminal (min 12 x 9)

render-models-title = 模型配置 · ↑↓选择 Enter确认 Esc返回

render-model-unavailable = { " " }· 不可用

render-model-current = 当前模型；确认不会创建新会话

render-model-switch = 切换后保留历史与草稿

render-models-empty = 未配置模型

render-models-help = ↑↓ 选择 · Enter 确认 · Esc 返回 · PgUp/PgDn 阅读详情

render-commands-title = { " " }命令{ " " }

render-observation-auto = 自动

render-observation-hidden = 隐藏

render-observation-open = 打开

render-observation-reset = [自动]

render-feedback-none = 无

render-configuration-valid = 当前设置有效

render-context-approaching = 接近阈值

render-context-threshold = 达到阈值

render-context-compacting = 压缩中

render-context-failed = 压缩失败

render-context-unmeasured = Context: 未测量

render-model-none = 未选模型

render-reasoning-off = 思考关

render-reasoning-default = 思考默认

render-reasoning-on = 思考开

render-welcome-title = 从一个问题开始，理解这份代码。

render-welcome-help = 在底部输入问题；/sessions 查看历史会话。

render-conversation-latest-key = [Ctrl+End 最新]

render-latest = [最新]

render-timeline-collapse = 时间线 Enter · 收起详情

render-timeline-expand = 时间线 Enter · 展开详情

render-observation-title = { " " }观察记录{ " " }

render-timeline-empty = 当前会话暂无执行事件。

render-record-unselected = 尚未选择记录。

render-record-no-body = 此记录没有工具正文。

render-details-title = { " " }详情 · Enter 返回{ " " }

render-observation-panel = 观察面板

render-metadata-collapse = [-] 会话与上下文  F3

render-metadata-expand = [+] 会话与上下文  F3

render-timeline-latest-key = [End 最新]

render-feedback-more = … F3 查看完整提示

render-input-running = 正在运行 · Esc 取消

render-input-steer = 补充当前任务 · Enter 发送 · F7 排队

render-input-empty = 描述问题，或输入 / 查看命令…

render-help-commands = 方向键选择 · Enter 填入 · Esc 关闭

render-help-input = Enter 提交 · Ctrl+J 换行 · F6 活动 · PgUp/PgDn 阅读

render-help-timeline = 方向键选择 · Enter 详情 · End 最新

render-help-detail = 方向键/翻页 阅读 · Enter 返回 · End 最新

render-help-metadata = 方向键/翻页 阅读 · F3 收起

render-help-activity = ↑↓ 选择 · ←→ 展开/收起 · F6 输入

render-help-steer-full = Enter 补充 · F7 排队 · Ctrl+J 换行 · Esc 取消

render-help-steer-queue = Enter 补充 · F7 排队 · Esc 取消

render-help-steer = Enter 补充 · Esc 取消

render-help-cancel = Esc 取消

render-help-running-full = Esc 取消 · F2 观察 · Ctrl+C 退出

render-help-running-short = Esc 取消 · Ctrl+C 退出

render-help-commands-short = ↑↓ 选择 · Enter 填入 · Esc 关闭

render-help-insert = Enter 填入 · Esc 关闭

render-help-input-short = Enter 提交 · Ctrl+J 换行 · F2 观察

render-help-timeline-short = ↑↓ 选择 · Enter 详情 · End 最新

render-help-detail-short = ↑↓ 阅读 · Enter 返回 · End 最新

render-help-metadata-short = ↑↓ 阅读 · F3 收起

render-help-send = Enter 提交

render-help-details = Enter 详情

render-help-back = Enter 返回

render-help-collapse = F3 收起

render-help-input-minimal = F6 输入

render-help-input-models = Enter 提交 · F4 模型 · Ctrl+Q 退出

render-details-prompt = Select a tool event and press Enter to expand its local details.

render-new-conversation = 新会话（尚未创建）

render-observation-control = [观察:{ $mode } F2]

render-reasoning-effort = 思考{ $effort }

render-context-guidance = 达到阈值时自动压缩；/new 开始空白会话

render-conversation-unread = [{ $count } 条新消息 · Ctrl+End 最新]

render-timeline-unread = [{ $count } 条新记录 · End 最新]

render-record-without-body = 记录: { $label }
    
    此记录没有工具正文。

render-details-summary = { $details }
    
    摘要: { $summary }
    完整记录: { $label }

render-summary-details = { $summary }
    完整记录: { $label }
    
    { $details }

render-input-lines = { $start }–{ $end } / { $count } 行

render-help-full = { $mode } · F2 观察 · F4 模型 · F8 设置 · Ctrl+Q 退出

render-metadata = 运行状态: { $activity }
    输入反馈: { $feedback }
    仓库: { $repository }
    模型: { $model }
    配置状态: { $configuration }
    { $identity }
    { $context }
    { $guidance }
    执行中：已开始且尚未结束的工具调用。

render-identity = 会话: { $thread }
    运行: { $session }

render-context-values = 上下文 { $tokens } / { $capacity } | { $percentage }%

render-context-percent = 上下文 { $percentage }%

render-context-normal = 正常

render-context-estimated = 估算

render-context-hybrid = 混合计量

render-context-gauge = 上下文 { $tokens } / { $capacity } 输入 · { $percentage }% · 压缩阈值 { $threshold } · { $source } · { $phase }

render-tool-details = 运行: { $session }
    调用: { $call }
    工具: { $tool }
    参数:
    { $arguments }
    
    输出{ $error }:
    { $output }

render-tool-pending = <等待中>

render-tool-error = （错误）
