# Command-line messages; placeholders are raw diagnostic details.
cli-data-unavailable = 本機資料目錄無法使用
cli-config-required = 本機資料目錄無法使用；請用 --config 指定設定檔
cli-logging-unavailable = 診斷日誌無法使用：{ $reason }
cli-logging-timeout = 診斷日誌關閉逾時，最後的記錄和健康摘要可能遺失
cli-logging-health = 診斷日誌：捨棄 { $dropped }，寫入失敗 { $writes }，維護失敗 { $maintenance }，過長 { $oversized }，競爭捨棄 { $contention }
cli-config-invalid = 應用程式設定無效 { $path }：{ $error }
cli-thread-recovery = 對話還原失敗：{ $error }
cli-subagent-managed = 子 Agent 記錄由上層對話管理，無法作為一般使用者對話開啟
cli-repository-binding = 儲存庫繫結失敗：{ $error }
cli-catalog-failed = 對話目錄無法使用：{ $error }
cli-no-model = 尚未選擇模型
cli-thread-usage = 用法：clew thread <create|show|compact> --state <thread.jsonl> [--repo <repository-root> | --summary-file <summary.md>]
    clew thread list --repo <repository-root> [--archived]
    clew thread <archive|restore> --id <conversation-id>
cli-thread-archived = 此對話已封存。請先執行 clew thread restore --id <conversation-id>，再繼續對話。
cli-thread-managed-id = --id 需要完整的受管對話 ID，不支援檔案路徑
cli-archive-active = 此對話正在另一個處理程序中開啟。請先關閉該工作階段，再封存或還原。
cli-thread-option = 未知對話選項：{ $option }
cli-summary-compact-only = --summary-file 僅適用於 thread compact
cli-thread-create = 對話建立失敗：{ $error }
cli-thread-show-options = thread show 不接受 --repo 或 --summary-file
cli-thread-inspect = 對話檢查失敗：{ $error }
cli-repo-create-only = --repo 僅適用於 thread create
cli-summary-read = 無法讀取壓縮摘要：{ $error }
cli-thread-compact = 對話壓縮失敗：{ $error }
cli-thread-action = 對話命令必須為 create、show、compact、list、archive 或 restore
cli-command-retired = { $command } 命令已移除；請使用 clew 進入互動對話
cli-command-unknown = 未知命令；請使用 clew [tui]、thread、config、mcp 或 logs
cli-config-value = --config 需要檔案路徑
cli-profile-value = --profile 需要模型設定名稱
cli-repo-value = --repo 需要儲存庫根目錄
cli-resume-value = --resume 需要對話 ID
cli-resume-invalid = --resume 需要完整對話 ID，不支援檔案路徑
cli-resume-not-found = 找不到對話 ID：{ $id }
cli-resume-ambiguous = 對話 ID 有重名，無法確定目標：{ $id }
cli-option-unknown = 未知選項：{ $option }
cli-target-repeated = 啟動目標選項只能指定一次：{ $option }
cli-binding-exclusive = --repo 與 --resume 無法同時使用
cli-interactive-question = 請在互動介面輸入問題，移除命令末尾的問題文字
cli-config-usage = 用法：clew config <path|restore> [--config <file>] [--repo <read-only-root>]
cli-config-restored = 應用程式設定已還原：{ $path }
cli-logging-inside-workspace = 日誌目錄位於所選工作區內，已停用診斷日誌。
cli-workspace-contains-data = 所選工作區包含 Clew 的資料目錄。請先切換至實際專案資料夾再執行 clew，或使用 clew --repo "<專案目錄>"。

# MCP 指令；保留指令名稱、參數及電腦讀取的欄位名稱。
cli-mcp-usage = 用法：clew mcp [--config PATH] [--repo DIR] <指令>
    list [--json]
    add ID --url URL [--oauth [--issuer URL] [--client-id ID]]
    add ID [--cwd RELATIVE_DIR] [--env-var NAME]... -- ABSOLUTE_PROGRAM [ARG]...
    check ID [--json]
    login ID | logout ID
    set-tools ID TOOL... | set-tools ID --clear
    set-resources ID allow|deny
    enable ID | disable ID | remove ID
    儲存不會啟動服務。檢查只列出工具，不會呼叫工具。
cli-mcp-workspace-unavailable = 無法開啟 MCP 工作區。請用 --repo 選擇可用的專案資料夾。
cli-mcp-config-path-unavailable = 無法確認 MCP 設定檔的位置。
cli-mcp-settings-error =
    { $code ->
        [mcp_tools_required] 啟用前請用 set-tools 選取工具，或用 set-resources 允許讀取資源。
        [mcp_stop_before_revoking] 請先停用服務，再移除最後一項授權。
        [version_conflict] 其他用戶端已變更設定。請重新讀取後再試。
        [mcp_server_exists] 已有相同 ID 的服務設定。
        [mcp_server_not_found] 找不到該 ID 對應的已儲存服務。
        [invalid_mcp_edit] 請檢查服務欄位及允許的工具名稱。
        [invalid_configuration] 目前的設定無效，未變更原檔。
        [busy] 其他用戶端正在儲存設定。請等儲存完成後重試。
        [protected_path] 請使用所選工作區之外的可信設定檔。
        [mcp_policy_unavailable] 無法確認工作區的受限權限。
       *[other] 無法完成 MCP 設定操作。
    }（{ $code }）
cli-mcp-format-error = 無法將 MCP 結果轉成 JSON。
cli-mcp-empty = 尚未設定 MCP 服務。
cli-mcp-local-program = 本機程式
cli-mcp-list-entry =
    { $id }（{ $transport }）· { $destination } · { $state ->
        [enabled] 已啟用
       *[disabled] 未啟用
    } · 未檢查 · 已選工具：{ $count } · 資源存取: { $resources ->
        [allowed] 設定允許
       *[denied] 設定拒絕
    }
cli-mcp-list-discovery =
    { $id }（{ $transport }）· { $destination } · { $state ->
        [enabled] 已啟用
       *[disabled] 未啟用
    } · 未檢查 · 自動探索可用工具（已排除 { $count } 項） · 資源存取: { $resources ->
        [allowed] 設定允許
       *[denied] 設定拒絕
    }
cli-mcp-cancel-handler-unavailable = 無法準備取消操作，未開始 MCP 檢查。
cli-mcp-check-summary =
    檢查：{ $status ->
        [available] 可用
        [unsupported-platform] 目前平台不支援
        [policy-denied] 未獲權限允許
        [cancelled] 已取消
       *[unavailable] 無法使用
    }；清理：{ $cleanup ->
        [reclaimed] 已回收程序群組
        [closed] 已關閉連線
        [not-started] 未啟動
       *[unconfirmed] 未能確認
    }。
cli-mcp-check-reason = 原因：{ $code }
cli-mcp-check-tools = 發現工具：{ $count }。未呼叫工具，也未變更設定。
cli-mcp-check-resources =
    資源能力: { $declaration ->
        [advertised] 服務已宣告
       *[not-advertised] 服務未宣告
    }. 本次檢查未列出或讀取資源。
cli-mcp-check-duplicate-name = { $name }（工具名稱重複）
cli-mcp-check-unsupported-schema = { $name }（不支援此參數結構）
cli-mcp-check-no-availability = 本次檢查未能確認服務可用。
cli-mcp-settings-saved =
    { $action ->
        [add] 設定已儲存，服務未啟用、未檢查。
        [set-tools] 工具選擇已儲存，未檢查或啟動服務。
        [set-resources] 資源存取設定已儲存。未檢查或啟動服務。
        [enable] 已在設定中啟用，未檢查或啟動服務。
        [disable] 已在設定中停用，仍保留服務定義及工具選擇。
       *[remove] 已從設定中移除服務定義。
    }
