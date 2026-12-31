ui-command-sessions = 查看并切换当前仓库的会话
ui-command-new = 新建空白会话，保留历史记录
ui-command-models = 选择模型配置，保留当前会话
ui-command-configure = 配置接入 · 发现模型 · 测试与启动默认
ui-command-settings = 打开应用设置
ui-command-language = 选择界面语言
ui-command-usage = 查看本对话累计的 token 用量
ui-usage-no-sample = 尚无模型请求
ui-usage-unreported = 未报告
ui-usage-anomaly = 数据异常
ui-usage-session = 本对话累计（主线程） · { $requests } 次请求 · 输入 { $input } · 缓存命中 { $ratio }（按计费输入）{ $cache_write ->
    [none] { "" }
   *[other] { " · 缓存写入 " }{ $cache_write }
} · 输出 { $output }
ui-usage-last = 上次请求（诊断） · { $model } · 输入 { $input } · 缓存命中 { $ratio }（按计费输入）{ $cache_write ->
    [none] { "" }
   *[other] { " · 缓存写入 " }{ $cache_write }
} · 输出 { $output }
ui-switch-running = 运行中无法切换模型；Esc 取消后再试
ui-switch-running-short = 运行中不可切换
ui-configure-running = 运行中无法配置接入；结束或取消后再试
ui-configure-running-short = 运行中不可配置
ui-exit-running = 任务运行中；Esc 取消后可正常退出，Ctrl+C 立即退出
ui-restored-unknown = 中断后工具结果未知；未自动重试该调用。
ui-restored-cancel = 回合已取消；上述持久事实已保留。
ui-restored-interrupt = 会话已中断；上述持久事实已保留。
ui-command-alias = 别名 { $alias } · { $description }
ui-submission = 问题尚未发送：{ $error }
ui-unknown-command = 未知命令：{ $command }；输入 / 查看命令
ui-restored-header = 已将 { $count } 条模型可见历史恢复到新会话。历史工具与已确认过程回复见工作过程；不重放旧运行状态。
ui-current-session = 当前会话：{ $session }
ui-restored-failure = 回合失败：{ $kind }。
ui-session-boundary = ── 会话 { $session } ──

ui-usage-history-incomplete = 历史统计不完整；仅累计已记录的请求

ui-usage-no-recorded-sample = 尚无已记录的模型用量
ui-command-compact = 压缩当前对话上下文
ui-compact-completed = 上下文已压缩。
ui-compact-empty = 当前没有可压缩的对话内容。
ui-compact-queue-paused = 已保留待发请求并暂停自动派发；提交新请求后继续。

ui-command-fork = 分叉到新会话；/fork history 选择已完成轮
fork-title = 从已完成轮分叉
fork-help = ↑↓ 选择 · Enter 分叉（包含所选轮）· Esc 返回
fork-scope-notice = 共用当前文件；不会回滚文件或转移正在运行的任务。
fork-no-source = 当前没有可分叉的受管会话。
fork-failed = 分叉失败：{ $detail }
fork-created-background = 已创建分叉 { $thread_id }，原会话仍在运行；可用 /sessions 打开新会话。
fork-truncated = 只显示最近 1000 个已完成轮。
fork-origin = 分叉自 { $source_id }，截至已保存历史点 { $cutoff }。
fork-no-completed-turn = 没有可以分叉的已完成轮。
fork-busy = 原会话正在运行，请明确选择之前已完成的轮。
fork-result-help = Enter / Esc 返回 · PgUp/PgDn 阅读回执
fork-working = 正在处理会话分叉…
fork-created-saved = 分叉已保存为 { $thread_id }；可用 /sessions 打开。

ui-usage-trend-title = 最近普通样本（旧 → 新，最多32次）
ui-usage-trend-row = { $index }：命中 { $ratio } · 读 { $read }{ $write ->
    [none] { "" }
   *[other] { " · 写 " }{ $write }
} · 计费输入 { $input } · 前缀：{ $changes }
ui-usage-context-title = 最近普通请求上下文 · 客户端估算（非服务端 tokenizer）
ui-usage-context-row = { $category }: ≈{ $tokens } tokens ({ $share })
ui-usage-context-unavailable = 上下文分项：暂无记录
ui-usage-prefix-unknown = 暂无对照
ui-usage-prefix-stable = 未变
ui-usage-prefix-rules = 规则/系统
ui-usage-prefix-tools = 工具定义
ui-usage-prefix-skills = 技能集合
ui-usage-prefix-model = 模型/路由/协议
ui-usage-prefix-checkpoint = 压缩检查点
ui-usage-category-images = 图片/附件
ui-usage-category-history = 对话历史
