ui-cancelled = 回合已取消
ui-history-error = 内部历史一致性错误
ui-compact-error = 自动压缩上下文失败
ui-compact-ineffective = 自动压缩未能缩减请求
ui-compact-limit = 自动压缩后上下文仍超限
ui-compact-token-limit = 自动压缩后上下文 token 仍超限
ui-persistence = 对话记录保存失败
ui-persistence-session = 记录保存失败后会话不可继续，请重新打开或新建
ui-selection-history-invalid = 当前历史无法安全构造目标请求，请检查历史完整性；原始记录未改写，也可新建对话继续
ui-selection-history-replay = 当前历史未通过所选接入的回放校验；请选择兼容模型，或新建对话
ui-sessions-unmanaged = 会话列表仅在托管 TUI 中可用；Esc 返回
ui-untitled = 未命名对话
ui-unrecoverable = 不可恢复的对话
ui-models-unmanaged = 模型选择仅支持托管 TUI；使用 --profile 启动指定模型
ui-byte-error = 上下文超限：{ $actual } bytes 超过 { $limit }
ui-token-error = 上下文超限：{ $actual } tokens 超过 { $limit }
ui-selection-rejected = 模型未切换：{ $error }
ui-selection-restored = 模型未切换：{ $error }。已用原配置恢复原模型，原对话记录保留
ui-selection-restore-failed = 模型未切换：{ $candidate }。原配置恢复也失败：{ $fallback }。当前无法继续提问；原对话路径保留：{ $path }。可重新选择模型尝试恢复，或新建对话
ui-session-not-ready = 会话未就绪：{ $error }；用 /sessions 重新打开或 /new 新建
ui-rename-failed = 标题保存失败：{ $error }；Enter 重试，Esc 取消
ui-sessions-failed = 会话列表读取失败：{ $error }；Ctrl+L 重试，Esc 返回
ui-model-unavailable = 模型不可用：{ $reason }

ui-command-running = 请先结束或取消当前任务，再使用 { $command }；输入已保留。

ui-repeated-tool-calls = 模型收到提醒后仍重复相同操作，本轮已暂停。请确认是否继续，或补充新的方向。
