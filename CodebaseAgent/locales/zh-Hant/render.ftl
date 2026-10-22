render-role-submitting = { $role }（傳送中）

render-role-submission-failed = { $role }（未送出 · 閒置時 Ctrl+U 取回）

render-role-audit = { $role }（未送出）

render-role-preview = { $role }（產生中 · 未送出）

render-terminal-small = 請放大終端（至少 12 × 9）

render-models-title = 模型設定 · ↑↓選擇 Enter確認 Esc返回

render-model-unavailable = { " " }· 無法使用

render-model-current = 目前模型；確認後保留此對話

render-model-switch = 切換後保留記錄與草稿

render-models-empty = 尚未設定模型

render-models-help = ↑↓ 選擇 · Enter 確認 · Esc 返回 · PgUp/PgDn 詳情

render-commands-title = { " " }指令{ " " }

render-observation-auto = 自動

render-observation-hidden = 隱藏

render-observation-open = 開啟

render-observation-reset = [自動]

render-feedback-none = 無

render-configuration-valid = 目前設定有效

render-context-approaching = 接近門檻

render-context-threshold = 達到門檻

render-context-compacting = 壓縮中

render-context-failed = 壓縮失敗

render-context-unmeasured = 上下文：尚未測量

render-model-none = 未選模型

render-reasoning-off = 思考關

render-reasoning-default = 思考預設

render-reasoning-on = 思考開

render-welcome-title = 從一個問題開始，理解這份程式碼。

render-welcome-help = 在下方輸入問題；/sessions 查看過往對話。

render-conversation-latest-key = [Ctrl+End 最新]

render-latest = [最新]

render-timeline-collapse = 時間軸 Enter · 收合詳情

render-timeline-expand = 時間軸 Enter · 展開詳情

render-observation-title = { " " }觀察記錄{ " " }

render-timeline-empty = 此對話尚無執行事件。

render-record-unselected = 尚未選擇記錄。

render-record-no-body = 此記錄沒有工具內容。

render-details-title = { " " }詳情 · Enter 返回{ " " }

render-observation-panel = 觀察面板

render-metadata-collapse = [-] 對話與上下文  F3

render-metadata-expand = [+] 對話與上下文  F3

render-timeline-latest-key = [End 最新]

render-feedback-more = … F3 查看完整提示

render-input-running = 執行中 · Esc 取消

render-input-steer = 補充目前任務 · Enter 傳送 · F7 排隊

render-input-empty = 描述問題，或輸入 / 查看指令…

render-help-commands = 方向鍵選擇 · Enter 填入 · Esc 關閉

render-help-input = Enter 送出 · Ctrl+J 換行 · F6 活動 · PgUp/PgDn 閱讀

render-help-timeline = 方向鍵選擇 · Enter 詳情 · End 最新

render-help-detail = 方向鍵/翻頁 閱讀 · Enter 返回 · End 最新

render-help-metadata = 方向鍵/翻頁 閱讀 · F3 收合

render-help-activity = ↑↓ 選擇 · ←→ 展開/收合 · F6 輸入

render-help-steer-full = Enter 補充 · F7 排隊 · Ctrl+J 換行 · Esc 取消

render-help-steer-queue = Enter 補充 · F7 排隊 · Esc 取消

render-help-steer = Enter 補充 · Esc 取消

render-help-cancel = Esc 取消

render-help-running-full = Esc 取消 · F2 觀察 · Ctrl+C 離開

render-help-running-short = Esc 取消 · Ctrl+C 離開

render-help-commands-short = ↑↓ 選擇 · Enter 填入 · Esc 關閉

render-help-insert = Enter 填入 · Esc 關閉

render-help-input-short = Enter 送出 · Ctrl+J 換行 · F2 觀察

render-help-timeline-short = ↑↓ 選擇 · Enter 詳情 · End 最新

render-help-detail-short = ↑↓ 閱讀 · Enter 返回 · End 最新

render-help-metadata-short = ↑↓ 閱讀 · F3 收合

render-help-send = Enter 送出

render-help-details = Enter 詳情

render-help-back = Enter 返回

render-help-collapse = F3 收合

render-help-input-minimal = F6 輸入

render-help-input-models = Enter 送出 · F4 模型 · F8 設定 · Ctrl+Q 離開

render-details-prompt = 選擇工具事件，按 Enter 展開詳情。

render-new-conversation = 新對話（尚未建立）

render-observation-control = [觀察:{ $mode } F2]

render-reasoning-effort = 思考{ $effort }

render-context-guidance = 達到門檻時自動壓縮；/new 開始空白對話

render-conversation-unread = [{ $count } 則新訊息 · Ctrl+End 最新]

render-timeline-unread = [{ $count } 筆新記錄 · End 最新]

render-record-without-body = 記錄：{ $label }
    
    此記錄沒有工具內容。

render-details-summary = { $details }
    
    摘要：{ $summary }
    完整記錄：{ $label }

render-summary-details = { $summary }
    完整記錄：{ $label }
    
    { $details }

render-input-lines = { $start }–{ $end } / { $count } 行

render-help-full = { $mode } · F2 觀察 · F4 模型 · F8 設定 · Ctrl+Q 離開

render-metadata = 執行狀態：{ $activity }
    輸入提示：{ $feedback }
    儲存庫：{ $repository }
    模型：{ $model }
    設定狀態：{ $configuration }
    { $identity }
    { $context }
    { $guidance }
    執行中：已開始且尚未結束的工具呼叫。

render-identity = 對話：{ $thread }
    執行：{ $session }

render-context-values = 上下文 { $tokens } / { $capacity } | { $percentage }%

render-context-percent = 上下文 { $percentage }%

render-context-normal = 正常

render-context-estimated = 估算

render-context-hybrid = 混合計量

render-context-gauge = 上下文 { $tokens } / { $capacity } 輸入 · { $percentage }% · 壓縮門檻 { $threshold } · { $source } · { $phase }

render-tool-details = 執行：{ $session }
    呼叫：{ $call }
    工具：{ $tool }
    參數：
    { $arguments }
    
    輸出{ $error }：
    { $output }

render-tool-pending = <等候中>

render-tool-error = （錯誤）
