diagnostics-operation-generation = 模型請求
diagnostics-service-error = 模型服務回傳錯誤，具體原因尚未識別；請查看診斷日誌中的錯誤碼
diagnostics-operation-probe = 連線測試
diagnostics-operation-catalog = 模型目錄取得
diagnostics-failed = { $operation }失敗：{ $reason }
diagnostics-http = HTTP { $status }；{ $reason }
diagnostics-authorization-http = ChatGPT 授權服務回傳 HTTP { $status }；請檢查代理與存取限制，必要時在 /configure 重新登入
diagnostics-usage-limit = ChatGPT 共用額度已達上限；Manage usage：https://chatgpt.com/settings/usage
diagnostics-usage-unavailable = ChatGPT 共用額度服務暫時無法使用；稍後重試或查看 Manage usage：https://chatgpt.com/settings/usage
diagnostics-siwc-auth = ChatGPT 帳號授權已失效；請在 /configure 重新登入
diagnostics-siwc-permission = ChatGPT 帳號或共用額度權限不足；請在 /configure 管理帳號與 Manage usage
diagnostics-siwc-rate = ChatGPT 請求頻率或共用額度受限；查看 Manage usage：https://chatgpt.com/settings/usage
diagnostics-balance = 帳戶餘額不足；請檢查該服務的帳戶餘額
diagnostics-mimo-auth = 驗證失敗；請在 /configure 核對 API / Token Plan 金鑰與端點是否相符
diagnostics-mimo-rate = 請求受限，可能是頻率限制或方案額度；請檢查方案狀態與請求頻率
diagnostics-moderation = 請求未通過內容審查；請檢查本次請求內容
diagnostics-authentication = 驗證失敗；請在 /configure 核對金鑰與連線位址
diagnostics-forbidden = 服務拒絕存取；請檢查帳戶權限、存取政策與連線位址，不能據此判定金鑰錯誤
diagnostics-catalog-missing = 找不到目錄位址；請檢查根位址與目錄介面，這不證明生成介面無法使用
diagnostics-resource-missing = 找不到請求位址或資源；請在 /configure 檢查根位址、介面協定與模型 ID，不能據此判定模型不存在
diagnostics-rate = 請求受限；請檢查請求頻率與服務額度
diagnostics-rejected = 服務拒絕請求；請檢查介面協定、模型 ID 與請求參數
diagnostics-reasoning-effort = 目前模型不接受所選思考參數；請在 /models 選擇支援的思考檔位或服務預設
diagnostics-server = 服務暫時無法使用；請稍後重試並檢查服務狀態
diagnostics-status = 服務回傳失敗狀態；請檢查連線設定與服務狀態
diagnostics-timeout = 網路等待逾時；請檢查網路與服務回應速度
diagnostics-connection = 未能建立連線；請檢查網路、代理與連線位址
diagnostics-proxy-config = 代理設定無效；請檢查系統代理或環境代理設定
diagnostics-proxy-automatic = 目前不支援自動代理設定；請使用受支援的系統、手動代理或直接連線設定
diagnostics-proxy-failed = 代理探索或連線失敗；請檢查代理是否可用後重試
diagnostics-transport-request = 請求傳輸失敗；請檢查連線位址與網路設定
diagnostics-transport = 網路傳輸失敗；請檢查網路與服務狀態
diagnostics-siwc-signin = ChatGPT 帳號需要登入或開放共用額度；請在 /configure 管理帳號
diagnostics-request-rejected = 請求遭拒；請檢查協定、模型 ID 與請求參數
diagnostics-unavailable = 服務或網路無法使用；請檢查網路與服務狀態
diagnostics-empty-response = 模型沒有傳回正文或工具呼叫。請檢查服務是否支援目前的協定
diagnostics-missing-terminal-event = 回應串流結束時缺少完成事件。請檢查網路或代理是否中斷了傳輸
diagnostics-incomplete-tool-identity = 模型傳回的工具呼叫缺少完整的識別碼或名稱。請檢查模型的工具呼叫支援
diagnostics-malformed-tool-arguments = 模型傳回的工具參數格式無效。請檢查模型的工具呼叫支援
diagnostics-duplicate-tool-call-id = 模型在同一批呼叫中重複使用了工具呼叫 ID。請檢查服務的工具呼叫相容性
diagnostics-provider-response-parse = 無法依目前協定解析模型回應。請核對接入協定，使用 clew logs 尋找診斷記錄
diagnostics-output-limit-reached = 模型輸出達到上限，本輪回應已截斷。可以輸入繼續，或調高模型輸出上限
diagnostics-context-window-exceeded = 本輪回應達到模型上下文視窗上限。請縮短輸入、整理上下文或切換更大容量的模型後繼續
diagnostics-model-refusal = 模型明確拒絕了本次回應。請調整請求後繼續
diagnostics-provider-paused = 模型服務明確暫停了本輪回應，尚未完成。本次回應未派發工具呼叫，可以繼續
diagnostics-malformed-function-call = 模型服務回報函式呼叫格式有誤。本次回應未派發工具呼叫，可以重試請求
diagnostics-history-projection-invalid = 對話歷史無法轉換為目前模型的請求格式。請切回原模型或開啟新對話
diagnostics-stream-rate-limited = 模型服務在回應串流中回報了限流。請稍後再試
diagnostics-quota-exhausted = 模型服務回報可用額度已耗盡。請檢查帳號配額或帳單
diagnostics-images-unsupported = 目前模型不支援這些圖片，請切換模型或移除圖片
diagnostics-invalid-response = 模型回應無效，具體原因未明。請使用 clew logs 尋找記錄，核對本輪的 model_attempt_failure 記錄
diagnostics-deadline = 本次等待已達期限；尚未確認伺服器是否停止
diagnostics-config-invalid = 設定欄位無效；請檢查欄位、模型協定與容量，草稿已保留
diagnostics-config-unreadable = 無法讀取設定檔；成功重新載入前無法儲存或還原
diagnostics-config-conflict = 設定版本已變更；草稿已保留，請重新載入並確認修改
diagnostics-config-busy = 另一個執行個體正在儲存設定；請稍候重試
diagnostics-config-protected = 設定位址受限或無法確認安全寫入範圍；請檢查檔案位置與符號連結，使用儲存庫外的設定檔
diagnostics-config-credentials = 本機憑證寫入失敗；請檢查系統憑證儲存區，設定未儲存，草稿已保留
diagnostics-config-write = 設定檔寫入失敗；請檢查目錄權限與磁碟空間，原設定已保留
diagnostics-config-backup = 沒有可還原的有效備份；請檢查設定檔或明確建立新設定
diagnostics-config-cleanup = { $reason }；新憑證清理失敗，未引用的憑證可能仍留在本機儲存區
diagnostics-probe-text = 一般問答
diagnostics-probe-tools = 工具往返
diagnostics-probe-capacity-invalid = 測試容量設定無效
diagnostics-probe-timeout = 測試逾時；尚未確認伺服器是否停止
diagnostics-probe-pass = { $kind }通過（僅本次樣本）
diagnostics-probe-mismatch = { $kind }未符合預期；問答通過不能取代工具通過
diagnostics-probe-cancelled = 測試已取消；尚未確認伺服器是否停止
diagnostics-probe-capacity = 測試請求超出設定容量；請編輯實際視窗／輸出預留
diagnostics-probe-failed = 測試執行失敗；請檢查模型設定
diagnostics-probe-no-result = 測試未回傳結果
diagnostics-probe-discard-cancelled = 測試已取消，未接受延遲結果
diagnostics-probe-stale = 設定或憑證已變更，測試結果已過期
diagnostics-config-structure = 設定結構無效：第 { $line } 行，第 { $column } 欄
diagnostics-config-read = 無法讀取設定：{ $path }

diagnostics-google-auth = Google 拒絕了目前的憑據，請檢查此接入的 Gemini API Key 或 Google ADC

diagnostics-google-permission = Google 拒絕了這次存取，請檢查目前模型與專案的權限

diagnostics-google-api-disabled = 目前專案未啟用此接入所用的 Google API

diagnostics-google-project = Google 回報了專案或計費設定問題，請檢查此接入的專案

diagnostics-google-model = Google 無法在目前接入使用該模型，請檢查模型 ID 與已選位置

diagnostics-google-request = Google 拒絕了請求格式或參數

diagnostics-google-blocked = Google 封鎖了這次回應，對話輪未完成

diagnostics-google-incomplete = Google 沒有傳回完整回應

diagnostics-vertex-adc-missing = 找不到標準 Google ADC 來源，請為 Vertex AI 設定應用程式預設憑據

diagnostics-vertex-adc-invalid = 標準 Google 憑據來源無效或不支援，請檢查應用程式預設憑據

diagnostics-vertex-adc-token = Google ADC 無法提供存取權杖，請檢查應用程式預設憑據

diagnostics-vertex-adc-retry = Google ADC 暫時無法更新權杖，驗證服務恢復後可重試

diagnostics-local-rejected = 本機設定、輸入或 Hook 拒絕了本次操作；請檢查本機提示和設定
