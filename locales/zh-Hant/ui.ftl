ui-command-sessions = 檢視並切換目前儲存庫的對話
ui-command-new = 建立空白對話，保留歷史記錄
ui-command-models = 選擇模型設定，保留目前對話
ui-command-configure = 設定連線、探索與測試模型
ui-command-settings = 開啟應用程式設定
ui-command-language = 選擇介面語言
ui-command-usage = 檢視本對話累計的 token 用量
ui-usage-no-sample = 尚無模型請求
ui-usage-unreported = 未回報
ui-usage-anomaly = 資料異常
ui-usage-session = 本對話累計（主執行緒） · { $requests } 次請求 · 輸入 { $input } · 快取命中 { $ratio }（依計費輸入）{ $cache_write ->
    [none] { "" }
   *[other] { " · 快取寫入 " }{ $cache_write }
} · 輸出 { $output }
ui-usage-last = 上次請求（診斷） · { $model } · 輸入 { $input } · 快取命中 { $ratio }（依計費輸入）{ $cache_write ->
    [none] { "" }
   *[other] { " · 快取寫入 " }{ $cache_write }
} · 輸出 { $output }
ui-switch-running = 執行中無法切換模型；按 Esc 取消後再試
ui-switch-running-short = 執行中無法切換
ui-configure-running = 執行中無法設定連線；結束或取消後再試
ui-configure-running-short = 執行中無法設定
ui-exit-running = 工作執行中；按 Esc 取消後退出，Ctrl+C 立即退出
ui-restored-unknown = 中斷後工具結果未知；未自動重試此呼叫。
ui-restored-cancel = 回合已取消；上述已儲存事實均予以保留。
ui-restored-interrupt = 工作階段已中斷；上述已儲存事實均予以保留。
ui-command-alias = 別名 { $alias } · { $description }
ui-submission = 問題尚未送出：{ $error }
ui-unknown-command = 未知指令：{ $command }；輸入 / 查看指令
ui-restored-header = 已將 { $count } 筆模型可見歷史復原至新工作階段。歷史工具與已確認過程回覆見工作過程；不重播舊執行狀態。
ui-current-session = 目前工作階段：{ $session }
ui-restored-failure = 回合失敗：{ $kind }。
ui-session-boundary = ── 工作階段 { $session } ──

ui-usage-history-incomplete = 歷史統計不完整；僅累計已記錄的請求

ui-usage-no-recorded-sample = 尚無已記錄的模型用量
ui-command-compact = 壓縮目前對話上下文
ui-compact-completed = 上下文已壓縮。
ui-compact-empty = 目前沒有可壓縮的對話內容。
ui-compact-queue-paused = 已保留待發請求並暫停自動派發；提交新請求後繼續。

ui-command-fork = 分叉到新對話；/fork history 選擇已完成輪次
fork-title = 從已完成輪次分叉
fork-help = ↑↓ 選擇 · Enter 分叉（包含所選輪次）· Esc 返回
fork-scope-notice = 共用目前檔案；不會還原檔案或轉移正在執行的工作。
fork-no-source = 目前沒有可分叉的受管對話。
fork-failed = 分叉失敗：{ $detail }
fork-created-background = 已建立分叉 { $thread_id }，原對話仍在執行；可用 /sessions 開啟新對話。
fork-truncated = 只顯示最近 1000 個已完成輪次。
fork-origin = 分叉自 { $source_id }，截至已儲存歷史點 { $cutoff }。
fork-no-completed-turn = 沒有可以分叉的已完成輪次。
fork-busy = 原對話正在執行，請明確選擇先前已完成的輪次。
fork-result-help = Enter / Esc 返回 · PgUp/PgDn 閱讀回執
fork-working = 正在處理對話分叉…
fork-created-saved = 分叉已儲存為 { $thread_id }；可用 /sessions 開啟。

ui-usage-trend-title = 最近普通樣本（舊 → 新，最多32次）
ui-usage-trend-row = { $index }：命中 { $ratio } · 讀 { $read }{ $write ->
    [none] { "" }
   *[other] { " · 寫 " }{ $write }
} · 計費輸入 { $input } · 前綴：{ $changes }
ui-usage-context-title = 最近普通請求上下文 · 用戶端估算（非服務端 tokenizer）
ui-usage-context-row = { $category }: ≈{ $tokens } tokens ({ $share })
ui-usage-context-unavailable = 上下文分項：暫無記錄
ui-usage-prefix-unknown = 暫無對照
ui-usage-prefix-stable = 未變
ui-usage-prefix-rules = 規則/系統
ui-usage-prefix-tools = 工具定義
ui-usage-prefix-skills = 技能集合
ui-usage-prefix-model = 模型/路由/協議
ui-usage-prefix-checkpoint = 壓縮檢查點
ui-usage-category-images = 圖片/附件
ui-usage-category-history = 對話歷史
