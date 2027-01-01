ui-cancelled = 回合已取消
ui-history-error = 內部歷史一致性錯誤
ui-compact-error = 自動壓縮上下文失敗
ui-compact-ineffective = 自動壓縮未能縮減請求
ui-compact-limit = 自動壓縮後上下文仍超限
ui-compact-token-limit = 自動壓縮後上下文 token 仍超限
ui-persistence = 對話記錄儲存失敗
ui-persistence-session = 記錄儲存失敗後無法繼續，請重新開啟或建立對話
ui-selection-history-invalid = 目前歷史無法安全建立目標請求。請檢查歷史完整性，或建立新對話；原始記錄未改寫。
ui-selection-history-replay = 目前歷史未通過所選連線的重播驗證；請選擇相容模型，或建立新對話
ui-sessions-unmanaged = 對話清單僅適用於受管 TUI；按 Esc 返回
ui-untitled = 未命名對話
ui-unrecoverable = 無法復原的對話
ui-models-unmanaged = 模型選擇僅適用於受管 TUI；請用 --profile 指定啟動模型
ui-byte-error = 上下文超限：{ $actual } bytes 超過 { $limit }
ui-token-error = 上下文超限：{ $actual } tokens 超過 { $limit }
ui-selection-rejected = 模型未切換：{ $error }
ui-selection-restored = 模型未切換：{ $error }。已用原設定復原原模型，保留原對話記錄
ui-selection-restore-failed = 模型未切換：{ $candidate }。原設定復原亦失敗：{ $fallback }。目前無法繼續提問；原對話保留於 { $path }。可重新選擇模型重試，或建立新對話
ui-session-not-ready = 工作階段尚未就緒：{ $error }；用 /sessions 重新開啟或 /new 建立
ui-rename-failed = 標題儲存失敗：{ $error }；按 Enter 重試，Esc 取消
ui-sessions-failed = 無法讀取對話清單：{ $error }；按 Ctrl+L 重試，Esc 返回
ui-model-unavailable = 模型無法使用：{ $reason }

ui-command-running = 請先結束或取消目前任務，再使用 { $command }；輸入已保留。

ui-repeated-tool-calls = 模型收到提醒後仍重複相同操作，本輪已暫停。請確認是否繼續，或補充新的方向。
