panel-confirm = 確認操作
panel-files = 設定檔
panel-file-opened = 已開啟檔案；儲存後按r重新載入
panel-file-loaded = 設定已載入；目前使用的模型維持不變
panel-file-conflict = { $error }；按r重新載入後檢查
panel-file-restore-confirm = 確定還原上一份有效備份？目前的檔案變更會另存為備份或損壞檔案，使用中的模型實例不會自動改變。
panel-file-empty-confirm = 確定建立空白設定？這會清除服務、模型、預設值及工具設定；原檔會備份，損壞檔案另行保留。
panel-file-accepted = 檔案結構已接受
panel-file-writable = 應用程式資料可寫入；禁止寫入繫結的儲存庫
panel-file-body = { $status }

    唯一設定檔：
    { $path }

    { $details }
    { $permission }

    o開啟系統編輯器（儲存後按r重載）
    r重新載入 · b還原備份
    n建立空白設定 · Esc返回
    ↑↓/PgUp/PgDn捲動
panel-confirm-hint = Enter確認 · Esc取消
panel-file-hint = o開啟 · r重載 · b還原 · n新建 · Esc返回
panel-session-recovery = 對話還原失敗：{ $error }；用 /sessions 重新開啟或 /new 新建
panel-model-removed = 目前模型設定已移除；使用 /models 選擇或修復後才能傳送新問題
panel-config-rejected = 設定檔未接受；保留原有設定：{ $error }
panel-config-pending = 設定更新尚未套用；本次執行保留原快照，閒置後使用 /models 選擇目前模型並確認
panel-tools-restart = 工具排程設定已變更；重新啟動後生效，目前執行範圍維持不變
panel-model-title = 選擇工作模型
panel-thinking-title = 選擇思考
panel-model-feedback = 模型選擇回饋
panel-model-no-match = 沒有符合的模型
panel-capability-unknown = 能力未知
panel-model-search = 輸入模型或服務名稱…
panel-search-prefix = 搜尋：
panel-protocol-unknown = 未知協定
panel-tag-chatgpt = [使用ChatGPT方案]
panel-tag-inapplicable = [不適用]
panel-tag-credentials = [缺憑證]
panel-tag-current = [目前]
panel-tag-unconfirmed = [能力未確認]
panel-model-hint-usage = ↑↓選擇 · Enter繼續 · F5更新 · Ctrl+U用量管理 · Esc返回 · F6採用自動預算
panel-model-hint-refresh = ↑↓選擇 · Enter繼續 · F5更新資料 · Esc返回 · F6採用自動預算
panel-model-hint = ↑↓ 選擇   Enter 繼續   Esc 返回
panel-thinking-hint-long = ↑↓選擇 · Enter使用並回對話 · Esc返回模型
panel-thinking-hint = ↑↓選擇 · Enter使用 · Esc返回
panel-model-problem = { $error }

    Enter/Esc返回選擇 · n在新對話使用
panel-policy-off = 關閉
panel-policy-service = 服務預設（可能開啟）
panel-policy-default = 開啟 · 模型預設等級
panel-policy-level = 開啟 · { $effort }
panel-catalog-time-unknown = 目錄更新時間未知
panel-catalog-clock = 目錄時間無法比較（本機時鐘變更）
panel-catalog-seconds = 目錄於{ $count }秒前更新
panel-catalog-minutes = 目錄於{ $count }分鐘前更新
panel-catalog-hours = 目錄於{ $count }小時前更新
panel-catalog-days = 目錄於{ $count }天前更新
panel-catalog-official = { $time } · 官網核對2026-10-13
panel-field-issue = 資料問題 { $index }/{ $total }：{ $issue } · PgUp/PgDn查看
panel-catalog-refreshing = { $service }：正在更新模型資料…
panel-catalog-fetching = { $service }：正在取得模型…
panel-catalog-retry-error = { $service }：{ $error }；F5重試
panel-catalog-error = { $service }：{ $error }
panel-catalog-small = { $service }：{ $count }個模型上下文容量不足，未加入工作清單；F5更新
panel-catalog-empty = { $service }：暫無可選模型；F5取得
panel-catalog-unfetched = { $service }：尚未取得模型；F5取得
panel-capability-summary = { $source } · 可用等級：{ $levels } · 預設：{ $default }{ $note }
panel-capability-unavailable = { $source } · 能力未知
panel-levels-unknown = 無／未知
panel-level-undeclared = 未宣告
panel-budget = 預算 上下文{ $context }/輸出{ $output } · 上限 { $context_limit }/{ $output_limit }
panel-limit-unknown = 未確認
panel-source-catalog = 目錄
panel-source-official = 官網參考
provider-reloaded = 已重新載入並保留修改欄位；請檢查後儲存
provider-bound = 已選擇此連線；請使用 /models 選擇模型，工作模型未自動變更
provider-shared-confirm = 尚未儲存；共用服務變更影響 { $count } 個模型，確認後請再次儲存：
    { $models }
provider-version-conflict = { $error }；Ctrl+R重新載入，保留修改欄位後檢查
provider-discard-exit = 再按Ctrl+Q捨棄草稿並結束；其他按鍵繼續編輯
provider-discard-back = 再按Esc捨棄草稿；其他按鍵繼續編輯
provider-title = 設定模型服務
provider-profile-title = 選擇要設定的模型
provider-siwc-title = ChatGPT帳號 (SIWC)
provider-custom-title = 自訂模型服務
provider-search = 輸入服務名稱…
provider-accounts = 帳號連線
provider-no-match = 沒有符合的服務
provider-add-model = 新增模型
provider-hint = ↑↓選擇 · Enter編輯 · F4中斷/刪除 · F8隱藏/顯示 · Ctrl+O檔案 · Esc返回
provider-siwc-hint = ↑↓選擇 · Enter執行 · O授權瀏覽器 · U用量管理 · R更新 · Esc返回／取消
provider-custom-hint = Tab切欄位 · Ctrl+S儲存 · Ctrl+K清金鑰 · Ctrl+R重載 · Esc返回
provider-submit-hint = Enter提交 · Esc返回
provider-edit-hint = Enter編輯 · Esc返回
provider-scroll-feedback = PgUp/PgDn捲動回饋 · { $hints }
provider-probing = 正在測試連線…
provider-config-unread = 設定未成功載入，保留草稿
provider-service-deleted = 服務已刪除，保留草稿；請重新新增
provider-type-changed = 服務類型已變更，保留草稿；請重新開啟此服務
provider-model-deleted = 模型已刪除，保留草稿；請重新新增
provider-digits-notice = 容量僅接受數字（0–9）
provider-key-required = 請輸入API key
provider-name-required = 請輸入服務名稱
provider-model-required = 請輸入遠端模型ID
provider-digits-required = 容量僅接受數字
provider-number-large = 容量數值過大
provider-context-invalid = 上下文長度須大於最大輸出長度，且兩者皆須大於0
provider-reserve-invalid = 上下文不足以保留既有輸出預留；Ctrl+O開啟設定檔調整
provider-name = 服務名稱
provider-api-url = API根網址
provider-api-key = API key（留空保留原值；Ctrl+K清除）
provider-model-id = 遠端模型ID
provider-protocol = 介面協定
provider-protocol-chat = OpenAI Chat Completions
provider-protocol-responses = OpenAI Responses
provider-context = 上下文長度
provider-output = 最大輸出長度
provider-default-context = 預設256k
provider-default-output = 預設4k
provider-test = [ 測試連線 ]
provider-save = [ 儲存 ]
account-cancel = 取消等待
account-browser = 重新開啟授權瀏覽器
account-verified = 已驗證帳號（未提供電子郵件）
account-select = 選擇連線編號 { $id } · { $email } · { $identity }／{ $plan }
account-add = 新增另一組連線
account-reauth = 重新登入／授權方案使用
account-disconnect = 中斷連線（保留設定與歷史）
account-refresh = 更新連線狀態
account-acknowledge = 知道了：使用你的ChatGPT方案
account-separate = ChatGPT帳號與API key服務分別儲存
account-connection = 連線編號 { $id } · { $email }
account-status = 身分：{ $identity }    方案使用：{ $plan }
account-incomplete = 連線尚未完成身分驗證，請繼續登入
account-choose = 選擇已儲存連線，或使用Continue with ChatGPT新增連線
account-loading = 正在讀取連線狀態…
account-plan-notice = 使用你的ChatGPT方案，可在ChatGPT設定中管理
account-signed-in = 已登入
account-authorized = 已授權
account-not-authorized = 未授權
account-signed-out = 未登入
account-unavailable = 無法使用
account-login-needed = 需要重新登入
account-refresh-uncertain = 更新結果不確定
account-reconnect = 需要恢復連線
account-manage-usage = 用量管理
panel-note-suffix = { " " }· { $note }
panel-detail-lines = { $first }
    { $rest }

panel-budget-modes = 上下文：{ $context } · 壓縮：{ $compaction } · 已儲存視窗來源：{ $source }

panel-budget-auto = 自動

panel-budget-manual = 手動／舊設定保留

panel-source-fallback = 用戶端預設

panel-budget-context = 上下文

panel-budget-output = 請求輸出

panel-budget-compaction = 壓縮點

panel-budget-output-limit = 輸出上限

panel-budget-source = 視窗來源

panel-budget-context-limit = 上下文上限

panel-model-manual = 手動

panel-model-manage = F5 更新資料   F6 採用自動預算

panel-model-manage-usage = F5 更新   F6 自動預算   Ctrl+U 用量管理
provider-lifecycle-saved = 接入設定已儲存；正在執行的任務繼續使用原設定。
provider-delete-confirm = 中斷此連線並移除其關聯的{ $count }個模型？對話歷史保留。
    { $affected }
provider-delete-changed = 設定已變更，請重新選擇接入並核對後刪除。
provider-delete-title = 中斷服務
provider-delete-hint = Enter 確認中斷 · Esc 取消
provider-key-cleared = 儲存時將清除已有認證綁定；空金鑰請求不傳送認證。
provider-hidden = 已隱藏

provider-vertex-required = 請輸入資源專案 ID 與位置。
provider-vertex-project = 資源專案 ID
provider-vertex-location = 位置（預設 global）
provider-google-model = 模型 ID（可選；儲存後也可新增）
provider-google-local-save = 僅本機儲存。填寫官方模型 ID 可註冊，不自動選為預設。
provider-google-reference = 官方參考：{ $model } · { $url } · 不代表存取權限
provider-google-hint = Tab 切欄位 · Enter 本機儲存 · F5 明確讀取 Developer 目錄 · Esc 返回
provider-vertex-hint = Tab 切欄位 · Enter 本機儲存 · Esc 返回
provider-vertex-local-save = 使用標準 Google ADC；儲存不會驗證存取權限，也不會變更憑據。
provider-vertex-disconnect = 不會刪除本機 Google ADC。

provider-vertex-auth = 驗證方式（←/→ 切換；儲存後固定）
provider-vertex-auth-adc = Google ADC
provider-vertex-auth-key = API Key
provider-vertex-key-local-save = 使用 Console 中綁定服務帳戶的 Key；僅本機儲存，/models 選擇模型。
