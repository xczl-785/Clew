// Authored settings UI only. Never translate provider data, names, paths or diagnostics.
import { translate } from "./i18n";
export const settingsCatalog: Record<string, [string, string]> = {
  "主题已保存，但索引未更新，请整理 MEMORY.md。": [
    "Topic saved, but the index was not updated. Repair MEMORY.md.",
    "主題已儲存，但索引未更新，請整理 MEMORY.md。",
  ],
  "主题已删除，但索引未更新，请整理 MEMORY.md。": [
    "Topic deleted, but the index was not updated. Repair MEMORY.md.",
    "主題已刪除，但索引未更新，請整理 MEMORY.md。",
  ],
  "记忆已在外部修改，请重新打开": [
    "Memory changed externally. Reopen it.",
    "記憶已在外部修改，請重新開啟",
  ],
  "先打开一个工作区，再管理它的记忆。": [
    "Open a workspace to manage its memory.",
    "先開啟工作區，再管理它的記憶。",
  ],
  "已保存；当前会话下一轮即生效。": [
    "Saved; available on the next turn.",
    "已儲存；目前會話下一輪即生效。",
  ],
  工作区记忆: ["Project memory", "工作區記憶"],
  "只保存在本机独立目录，不修改代码库，也不授予工具权限。不要保存密钥或凭据。":
    [
      "Stored privately on this computer, outside the repository. Notes grant no tool permissions. Never save keys or credentials.",
      "只儲存在本機獨立目錄，不修改程式碼庫，也不授予工具權限。不要儲存金鑰或憑據。",
    ],
  关闭自动记忆: ["Disable auto memory", "關閉自動記憶"],
  开启自动记忆: ["Enable auto memory", "開啟自動記憶"],
  "索引超过 200 行或 25 KiB。请精简 MEMORY.md，完整主题文件仍保留。": [
    "Index exceeds 200 lines or 25 KiB. Shorten MEMORY.md; full topic files are retained.",
    "索引超過 200 行或 25 KiB。請精簡 MEMORY.md，完整主題檔案仍保留。",
  ],
  搜索记忆: ["Search memory", "搜尋記憶"],
  检索: ["Search", "檢索"],
  更多结果: ["More results", "更多結果"],
  "主题文件名（.md）": ["Topic filename (.md)", "主題檔案名稱（.md）"],
  编辑项目记忆: ["Edit project memory", "編輯專案記憶"],
  "记忆已删除。": ["Memory deleted.", "記憶已刪除。"],
  删除文件: ["Delete file", "刪除檔案"],
  "预览沉淀到 AGENTS.md": [
    "Preview promotion to AGENTS.md",
    "預覽沉澱到 AGENTS.md",
  ],
  "待写入：": ["Write preview:", "待寫入："],
  "AGENTS.md 写入预览": ["AGENTS.md write preview", "AGENTS.md 寫入預覽"],
  "已保留原有规则并写入项目 AGENTS.md。": [
    "Saved to project AGENTS.md, preserving existing rules.",
    "已保留原有規則並寫入專案 AGENTS.md。",
  ],
  确认这份内容: ["Confirm this content", "確認這份內容"],

  已复制回调地址: ["Redirect URI copied", "已複製回呼網址"],
  部分权限待授权: ["Some permissions are missing", "部分權限待授權"],
  只读: ["Read only", "唯讀"],
  仅写入: ["Write only", "僅寫入"],
  读写已授权: ["Read and write access", "讀寫已授權"],
  "授权已过期，请重试。": [
    "Authorization expired. Try again.",
    "授權已過期，請重試。",
  ],
  "账号不一致，原连接已保留。请先断开再换号。": [
    "Account mismatch. Your connection was preserved. Disconnect before switching accounts.",
    "帳戶不符，原連線已保留。請先中斷連線再更換帳戶。",
  ],
  "请检查 Web 客户端 ID 和密钥。": [
    "Check the Web client ID and secret.",
    "請檢查 Web 用戶端 ID 和密鑰。",
  ],
  "未获得独立刷新令牌，请重新授权。": [
    "No new refresh token was issued. Authorize again.",
    "未取得新更新權杖，請重新授權。",
  ],
  "没有获得所选权限，请重新授权。": [
    "Required permissions are missing. Authorize again.",
    "未取得所選權限，請重新授權。",
  ],
  "服务 API 尚未启用，请在下方启用所选 API 后重试。": [
    "Enable the selected APIs and try again.",
    "請啟用所選 API 後重試。",
  ],
  "本机回调端口 42863 已占用，请结束其他授权后重试。": [
    "Local port 42863 is in use. Finish other sign-ins and try again.",
    "本機回呼連接埠 42863 已佔用，請結束其他授權後重試。",
  ],
  "请选择有效的 Google Web 或桌面客户端 JSON。": [
    "Choose a valid Google Web or Desktop client JSON file.",
    "請選擇有效的 Google Web 或桌面用戶端 JSON。",
  ],
  "回调地址不匹配。请登记上方地址并重新下载 JSON。": [
    "Redirect URI mismatch. Register the URI above and download the JSON file again.",
    "回呼網址不符。請登記上方網址並重新下載 JSON。",
  ],
  "请创建 Web 应用客户端，桌面客户端不能用于此回调。": [
    "Create a Web application client. Desktop clients cannot use this redirect URI.",
    "請建立 Web 應用程式用戶端。桌面用戶端無法使用此回呼網址。",
  ],
  管理客户端: ["Manage clients", "管理用戶端"],
  "启用所选 API": ["Enable selected APIs", "啟用所選 API"],
  "请在浏览器中完成 Google 授权。": [
    "Finish signing in to Google in your browser.",
    "請在瀏覽器中完成 Google 授權。",
  ],
  "Client ID（留空沿用当前客户端）": [
    "Client ID (leave blank to keep the current client)",
    "Client ID（留空沿用目前用戶端）",
  ],
  手动填写: ["Enter manually", "手動填寫"],
  "选择或拖入 JSON，验证后自动授权": [
    "Choose or drop JSON to start authorization",
    "選擇或拖入 JSON，驗證後自動授權",
  ],
  使用外部应用: ["Use an external app", "使用外部應用程式"],
  创建个人模式客户端: ["Create personal client", "建立個人模式用戶端"],
  "支持 Web 或桌面客户端 JSON；Web 客户端需登记下方回调地址。": [
    "Import a Web or Desktop client JSON file. Web clients must register the redirect URI below.",
    "支援 Web 或桌面用戶端 JSON；Web 用戶端需登記下方回呼網址。",
  ],
  "将使用原账号验证新客户端。验证失败时保留当前连接。": [
    "Verify with the current account. If verification fails, your current connection stays active.",
    "使用原帳戶驗證新用戶端。驗證失敗時保留目前連線。",
  ],
  更换客户端或密钥: ["Replace client or secret", "更換用戶端或密鑰"],
  "同时清除此设备上的 Google 授权？": [
    "Also clear Google access on this device?",
    "同時清除此裝置上的 Google 授權？",
  ],
  清除客户端: ["Clear client", "清除用戶端"],
  更新授权: ["Update access", "更新授權"],
  客户端已保存: ["Client saved", "已儲存用戶端"],
  "连接 Google": ["Connect Google", "連接 Google"],
  "连接 Google Workspace": [
    "Connect Google Workspace",
    "連接 Google Workspace",
  ],
  复制回调地址: ["Copy redirect URI", "複製回呼網址"],
  服务与权限: ["Services and permissions", "服務與權限"],
  写入待授权: ["Write access pending", "寫入待授權"],
  "请在此设备上连接 Google Workspace。": [
    "Connect Google Workspace on this device.",
    "請在此裝置上連接 Google Workspace。",
  ],
  "当前会话的工具目录已达上限。请减少启用的工具。": [
    "This session’s tool catalog is full. Enable fewer tools.",
    "目前會話的工具目錄已達上限。請減少啟用的工具。",
  ],
  "部分 MCP 服务未能加载。": [
    "Some MCP servers could not be loaded.",
    "部分 MCP 服務未能載入。",
  ],
  "下列已授权工具本次不可用，保存新选择时将移除这些授权。": [
    "These previously allowed tools are unavailable. Saving a new selection will remove their grants.",
    "下列已授權工具本次無法使用，儲存新選擇時將移除這些授權。",
  ],
  "服务拒绝了当前凭证或权限。请检查令牌或重新授权。": [
    "The service rejected these credentials or permissions. Check your token or sign in again.",
    "服務拒絕了目前憑證或權限。請檢查權杖或重新授權。",
  ],
  "已连接服务，但没有找到所选工具。请检查工具类别与选择。": [
    "Connected, but none of the selected tools were found. Check your tool categories and selection.",
    "已連線服務，但沒有找到所選工具。請檢查工具類別與選擇。",
  ],
  "服务返回的工具目录不完整或超过限制，暂时无法加载。": [
    "The service returned an incomplete or oversized tool catalog. It could not be loaded.",
    "服務返回的工具目錄不完整或超過限制，暫時無法載入。",
  ],
  "已连接服务，但 Clew 暂时无法识别所选工具的参数格式。": [
    "Connected, but Clew cannot read the selected tools’ parameter schemas yet.",
    "已連線服務，但 Clew 暫時無法識別所選工具的參數格式。",
  ],
  "可用工具已连接；部分所选工具未加载，请查看本页的工具说明。": [
    "Available tools are connected. Some selected tools were skipped; see the tool details on this page.",
    "可用工具已連線；部分所選工具未載入，請查看本頁的工具說明。",
  ],
  "无法连接服务。请检查网络、代理或服务状态。": [
    "Could not connect. Check your network, proxy, or the service status.",
    "無法連線服務。請檢查網路、代理或服務狀態。",
  ],
  "以下所选工具未加载，其余可用工具不受影响：": [
    "These selected tools were not loaded. Other available tools still work:",
    "以下所選工具未載入，其餘可用工具不受影響：",
  ],

  仅允许读取: ["Read-only", "僅允許讀取"],
  "插件已安装。": ["Plugin installed.", "外掛程式已安裝。"],
  "凭证已保存。": ["Credential saved.", "憑證已儲存。"],
  "凭证已清除。": ["Credential cleared.", "憑證已清除。"],
  重试卸载: ["Retry uninstall", "重試解除安裝"],
  已保存凭证: ["Credential saved", "已儲存憑證"],
  保存凭证: ["Save credential", "儲存憑證"],
  "GitHub 远程工具": ["GitHub remote tools", "GitHub 遠端工具"],
  "登录 GitHub": ["Sign in to GitHub", "登入 GitHub"],
  "正在向 GitHub 申请设备码…": [
    "Requesting a device code from GitHub…",
    "正在向 GitHub 申請裝置碼…",
  ],
  "取得设备码后，Clew 会弹窗提示。": [
    "Clew will show the code in a dialog when it arrives.",
    "取得裝置碼後，Clew 會在彈出視窗中提示。",
  ],
  "请在弹窗中确认打开 GitHub": [
    "Confirm opening GitHub in the dialog",
    "請在彈出視窗中確認開啟 GitHub",
  ],
  "请在浏览器中输入设备码并确认授权。": [
    "Enter the device code in your browser and approve access.",
    "請在瀏覽器中輸入裝置碼並確認授權。",
  ],
  "无法打开 GitHub 授权页。请检查默认浏览器设置后重试。": [
    "Could not open the GitHub authorization page. Check your default browser settings and try again.",
    "無法開啟 GitHub 授權頁。請檢查預設瀏覽器設定後重試。",
  ],
  "记下弹窗中的设备码，前往 GitHub 完成授权。": [
    "Note the device code from the dialog and enter it on GitHub.",
    "記下彈出視窗中的裝置碼，前往 GitHub 完成授權。",
  ],
  "gh 与插件独立登录。插件登录或断开不会更改本机 gh 的账号。": [
    "The gh CLI signs in separately. Connecting or disconnecting the plugin leaves your local gh account unchanged.",
    "gh 與外掛程式各自登入。外掛程式登入或中斷連線不會變更本機 gh 的帳號。",
  ],
  "关闭只读后，Agent 可在所选类别内创建或编辑 Issue 和 PR，仍需 GitHub 授予相应写入权限。":
    [
      "With read-only off, the agent can create or edit issues and PRs in selected groups if GitHub grants write access.",
      "關閉唯讀後，Agent 可在所選類別內建立或編輯 Issue 和 PR，仍需 GitHub 授予對應的寫入權限。",
    ],
  "设备码已过期，请重新登录 GitHub。": [
    "Device code expired. Sign in to GitHub again.",
    "裝置碼已過期，請重新登入 GitHub。",
  ],
  "GitHub 授权被拒绝。": [
    "GitHub authorization was denied.",
    "GitHub 授權遭拒。",
  ],
  "GitHub 应用未启用设备登录或客户端 ID 无效。": [
    "The GitHub App does not have device login enabled or its client ID is invalid.",
    "GitHub 應用程式未啟用裝置登入或用戶端 ID 無效。",
  ],
  文档查询: ["Documentation lookup", "文件查詢"],
  文档查阅指南: ["Documentation guide", "文件查閱指南"],
  "GitHub 工作流技能": ["GitHub workflow skill", "GitHub 工作流程技能"],
  "Notion 工作区工具": ["Notion workspace tools", "Notion 工作區工具"],
  "Notion 使用指南": ["Notion guide", "Notion 使用指南"],
  "Google Workspace 工具": ["Google Workspace tools", "Google Workspace 工具"],
  "Google Workspace 使用指南": [
    "Google Workspace guide",
    "Google Workspace 使用指南",
  ],
  插件工具: ["Plugin tools", "外掛程式工具"],
  配套技能: ["Companion skill", "配套技能"],
  "备选方式：本机 gh 命令行": [
    "Alternative: local gh CLI",
    "備選方式：本機 gh 命令列",
  ],
  "让 Clew 使用 gh 时，请在对话中说明。受限命令默认断网，可只为这条命令批准联网。":
    [
      "Ask Clew to use gh explicitly. Restricted commands are offline by default; you can approve network access for that command only.",
      "若要讓 Clew 使用 gh，請在對話中說明。受限指令預設不連網，可只核准這條指令連網。",
    ],
  "需要创建或更改内容时，请在下方开启相应权限。": [
    "To create or change content, enable the relevant write access below.",
    "需要建立或變更內容時，請在下方開啟相應權限。",
  ],
  "远程工具未连接，仍可使用配套技能。": [
    "The remote tools aren’t connected. The companion skill is still available.",
    "遠端工具尚未連線，仍可使用配套技能。",
  ],
  远程工具权限: ["Remote tool permissions", "遠端工具權限"],
  只读模式: ["Read-only mode", "唯讀模式"],
  可用类别: ["Tool categories", "可用類別"],
  "默认只读。开启写入后，操作仍按当前会话权限处理。": [
    "Read-only by default. Writes follow the current session’s permissions.",
    "預設唯讀。開啟寫入後，操作仍依目前對話的權限處理。",
  ],
  技术信息: ["Technical details", "技術資訊"],
  "可以使用已开启的 Google Workspace 工具。": [
    "Your enabled Google Workspace tools are ready.",
    "可以使用已開啟的 Google Workspace 工具。",
  ],
  "完成前两步后，在这里检查本机工具和登录状态。": [
    "Finish the first two steps, then check the local tool and sign-in status here.",
    "完成前兩步後，在這裡檢查本機工具和登入狀態。",
  ],
  "无需配置，即可实时查阅开源库与框架的最新官方文档和代码示例。": [
    "Look up the latest official docs and code examples for open-source libraries and frameworks, without setup.",
    "免設定即可查閱開放原始碼程式庫與框架的最新官方文件和程式碼範例。",
  ],
  "查看 GitHub 仓库、Issue 和 PR，需要时也可编辑。": [
    "Work with GitHub repositories, issues, and pull requests.",
    "查看 GitHub 儲存庫、Issue 和 PR，需要時也可編輯。",
  ],
  "搜索和阅读 Notion 工作区，需要时也可编辑。": [
    "Search and read your Notion workspace, with editing when enabled.",
    "搜尋與閱讀 Notion 工作區，需要時也可編輯。",
  ],
  "通过 Google 授权使用 Drive 和 Gmail 工具，默认只读。": [
    "Use Drive and Gmail tools with Google OAuth. Read-only by default.",
    "透過 Google 授權使用 Drive 和 Gmail 工具，預設唯讀。",
  ],
  "打开时只能查看。关闭后，Agent 可以使用编辑工具。": [
    "Keep this on to only read. Turn it off to allow editing.",
    "開啟時只能查看。關閉後，Agent 可以使用編輯工具。",
  ],
  仓库: ["Repositories", "儲存庫"],
  "允许搜索文件并读取内容。": [
    "Allow searching files and reading their contents.",
    "允許搜尋檔案及讀取內容。",
  ],
  "允许搜索会话并读取邮件。": [
    "Allow searching threads and reading messages.",
    "允許搜尋對話及閱讀郵件。",
  ],
  "允许 Drive 写入": ["Allow Drive writes", "允許 Drive 寫入"],
  "允许 Gmail 写入": ["Allow Gmail writes", "允許 Gmail 寫入"],
  "让 Agent 创建和上传文件，仍需按会话权限处理。": [
    "Let the agent create and upload files with your permission.",
    "讓 Agent 建立和上傳檔案，仍依目前對話權限處理。",
  ],
  "让 Agent 写草稿、发邮件和回复，仍需按会话权限处理。": [
    "Let the agent draft, send, and reply to email with your permission.",
    "讓 Agent 寫草稿、寄送和回覆郵件，仍依目前對話權限處理。",
  ],
  "查看仓库、Issue 和 PR": [
    "Browse repositories, issues, and pull requests",
    "查看儲存庫、Issue 和 PR",
  ],
  "请先登录服务，再测试连接。": [
    "Sign in to the service before testing the connection.",
    "請先登入服務，再測試連線。",
  ],
  "暂时无法从系统读取或保存凭证。": [
    "Could not access the system credential store.",
    "暫時無法從系統讀取或儲存憑證。",
  ],
  "将移除插件及其工具和技能。本机登录状态不变。": [
    "Remove the plugin, its tools, and its skill. Your local sign-in is unchanged.",
    "將移除外掛程式及其工具和技能。本機登入狀態不變。",
  ],
  "将删除这个插件的服务、技能和凭证。手动添加的服务不受影响。": [
    "Remove this plugin’s service, skill, and saved credentials. Manually added services are not affected.",
    "將刪除此外掛程式的服務、技能和憑證。手動新增的服務不受影響。",
  ],
  "查看服务和工具是否可用。": [
    "Check whether the service and its tools are available.",
    "查看服務和工具是否可用。",
  ],
  "插件已停用，本机登录不受影响。": [
    "Plugin disabled. Your local sign-in is unchanged.",
    "外掛程式已停用，本機登入不受影響。",
  ],
  "登录状态已变更。确认账号后重新检测。": [
    "Your sign-in changed. Check the account and try again.",
    "登入狀態已變更。確認帳戶後重新檢查。",
  ],
  "确认命令能在终端运行，再重新检测。": [
    "Make sure the command works in your terminal, then check again.",
    "確認指令可在終端機執行，再重新檢查。",
  ],
  "请先登录或添加凭证，再检查工具。": [
    "Sign in or add a credential, then check for tools again.",
    "請先登入或新增憑證，再檢查工具。",
  ],
  "权限不足，请检查服务授权。": [
    "Check the permissions granted by the service.",
    "權限不足，請檢查服務授權。",
  ],
  "没有找到工具，请检查服务连接和登录状态。": [
    "No tools found. Check the connection and sign-in status.",
    "沒有找到工具，請檢查服務連線和登入狀態。",
  ],
  "已取消检查。": ["Check canceled.", "已取消檢查。"],
  "等待本机确认后使用可用工具。": [
    "Available tools need confirmation on this device.",
    "可用工具需在本機確認後啟用。",
  ],
  文件中的工具排除项: ["Tools excluded in the file", "檔案中的工具排除項"],
  本机生效的工具排除项: [
    "Locally active tool exclusions",
    "本機生效的工具排除項",
  ],
  默认使用可用工具: ["Use available tools by default", "預設使用可用工具"],
  可用工具: ["Available tools", "可用工具"],
  "已排除 ": ["Excluded ", "已排除 "],
  "该服务的工具未启用。": [
    "Tools for this service are disabled.",
    "此服務的工具未啟用。",
  ],
  "可用工具默认启用；可以按需关闭单项工具。": [
    "Available tools are enabled by default. Turn off individual tools as needed.",
    "可用工具預設啟用；可視需要停用個別工具。",
  ],
  "工具设置已保存。": ["Tool settings saved.", "工具設定已儲存。"],
  "找到工具了。勾选后保存，即可允许 Agent 使用。": [
    "Tools found. Select and save the ones the agent may use.",
    "已找到工具。勾選並儲存即可讓 Agent 使用。",
  ],
  恢复后启用: ["Enable after restoring", "恢復後啟用"],
  恢复后保持停用: ["Keep disabled after restoring", "恢復後保持停用"],
  "本机还没有这个版本的插件。恢复后可查看它的工具和技能。": [
    "This version is missing on this device. Restore it to see its tools and skill.",
    "本機還沒有這個版本的外掛程式。恢復後可查看它的工具和技能。",
  ],
  "还没有允许使用的工具。先检查，再勾选需要的工具。": [
    "No tools are allowed yet. Check for tools, then select the ones you need.",
    "還沒有允許使用的工具。請先檢查，再勾選需要的工具。",
  ],
  连接时确认登录状态: ["Check sign-in when connecting", "連線時確認登入狀態"],
  需要登录或凭证: ["Sign-in or credential required", "需要登入或憑證"],
  检查可用工具: ["Check for available tools", "檢查可用工具"],
  保存所选工具: ["Save selected tools", "儲存所選工具"],
  停用所有工具: ["Disable all tools", "停用所有工具"],
  "无法读取这个插件或配置文件。请核对来源和版本。": [
    "Could not read this plugin or configuration file. Check the source and version.",
    "無法讀取此外掛程式或設定檔。請核對來源和版本。",
  ],
  由插件添加: ["Added by a plugin", "由外掛程式新增"],
  "暂时无法读取或保存登录信息。": [
    "Could not access saved sign-in information.",
    "暫時無法讀取或儲存登入資訊。",
  ],
  "这个配置文件不能在这里修改。": [
    "This configuration file cannot be edited here.",
    "無法在這裡修改這個設定檔。",
  ],
  "服务响应超时，请重试。": [
    "The service timed out. Try again.",
    "服務回應逾時，請再試。",
  ],
  "无法确认服务已关闭，此次检查未通过。": [
    "Could not confirm the service closed. The check did not pass.",
    "無法確認服務已關閉，這次檢查未通過。",
  ],
  "当前工作区不允许运行这个服务。": [
    "This service can’t run in the current workspace.",
    "目前的工作區不允許執行這個服務。",
  ],
  "服务地址或连接设置不符合安全要求。": [
    "The service address or connection settings do not meet security requirements.",
    "服務位址或連線設定不符合安全要求。",
  ],
  "无法连接服务或获取工具列表，请检查配置。": [
    "Could not connect or get the tool list. Check the service settings.",
    "無法連線或取得工具清單，請檢查設定。",
  ],
  "连接成功。": ["Connection succeeded.", "連線成功。"],
  "添加服务后，可测试连接并选择允许的工具。": [
    "After adding the service, test the connection and choose which tools to allow.",
    "新增服務後，可測試連線並選擇允許使用的工具。",
  ],
  "本地 STDIO MCP 服务需要已登记的项目作为工作目录。请在工作台通过「打开文件夹」登记项目后重试。":
    [
      "A local STDIO MCP server needs a registered project as its working directory. Use Open Folder in the workbench to register a project, then try again.",
      "本機 STDIO MCP 服務需要已登記的專案作為工作目錄。請在工作台透過「開啟資料夾」登記專案後再試。",
    ],
  "无法连接这个服务，请检查地址和访问设置。": [
    "Could not connect to this service. Check its address and access settings.",
    "無法連線至這個服務，請檢查位址和存取設定。",
  ],
  "本次授权不符合服务的连接安全要求，未继续。": [
    "Authorization stopped because the connection did not meet the service security requirements.",
    "由於連線不符合服務的安全要求，已停止授權。",
  ],
  免配置查阅最新官方文档和代码示例: [
    "Latest official docs and code examples, no setup needed",
    "免設定即可查閱最新官方文件和程式碼範例",
  ],
  "搜索和读取 Notion 工作区": [
    "Search and read your Notion workspace",
    "搜尋與閱讀 Notion 工作區",
  ],
  "搜索和读取 Drive 文件与 Gmail 邮件": [
    "Search and read Drive files and Gmail",
    "搜尋與閱讀 Drive 檔案和 Gmail 郵件",
  ],
  "无法解析服务域名。请检查 DNS 设置后重试。": [
    "The service’s hostname could not be resolved. Check your DNS settings and try again.",
    "無法解析服務網域。請檢查 DNS 設定後再試。",
  ],
  "DNS 未返回可校验的公网地址，未连接服务。请检查代理的 DNS 设置。": [
    "DNS did not return a verifiable public address. The service was not contacted. Check your proxy’s DNS settings.",
    "DNS 未傳回可驗證的公用位址，未連線至服務。請檢查代理伺服器的 DNS 設定。",
  ],
  "未能通过代理连接服务。请检查代理设置和兼容性后重试。": [
    "Could not reach the service through the proxy. Check your proxy settings and compatibility, then try again.",
    "無法透過代理伺服器連線至服務。請檢查代理設定及相容性後再試。",
  ],
  "连接或请求超时。请检查网络后重试。": [
    "The connection or request timed out. Check your network and try again.",
    "連線或要求逾時。請檢查網路後再試。",
  ],
  "无法连接到 GitHub。请检查网络或代理后重试。": [
    "Could not connect to GitHub. Check your network or proxy and try again.",
    "無法連線至 GitHub。請檢查網路或代理伺服器後再試。",
  ],
  停用: ["Disable", "停用"],
  设置: ["Settings", "設定"],
  卸载: ["Uninstall", "解除安裝"],
  管理: ["Manage", "管理"],
  插件操作: ["Plugin actions", "外掛程式操作"],
  "更多插件操作：": ["More actions: ", "更多外掛程式操作："],
  "查看插件：": ["View plugin: ", "查看外掛程式："],
  "完成授权后可以测试连接。": [
    "Finish authorization to test the connection.",
    "完成授權後即可測試連線。",
  ],
  连接测试: ["Connection test", "連線測試"],
  未检测: ["Not checked", "未檢查"],
  "读取可用 · 写入待授权": [
    "Reads available · write authorization needed",
    "可讀取 · 寫入待授權",
  ],
  "读取可用 · 写入待检测": [
    "Reads available · write access not yet checked",
    "可讀取 · 寫入待檢查",
  ],
  读取已授权: ["Read access authorized", "讀取已授權"],
  读取检查通过: ["Read access checked", "讀取檢查通過"],
  "读取仍可用。写入待授权，处理入口在对应开关旁。": [
    "Reads are still available. Finish write authorization next to the relevant switch.",
    "仍可讀取。寫入待授權，請從對應開關旁處理。",
  ],
  "读取仍可用。写入待检测，处理入口在对应开关旁。": [
    "Reads are still available. Check write access next to the relevant switch.",
    "仍可讀取。寫入待檢查，請從對應開關旁處理。",
  ],
  "读取仍可用。复制授权命令，在终端为所选服务完成授权后重新检测。": [
    "Reads are still available. Copy the command, authorize the selected services in a terminal, then recheck.",
    "仍可讀取。請複製授權指令，在終端為所選服務完成授權後重新檢查。",
  ],
  "先重新检测本机是否已有写入权限。": [
    "Recheck whether this device already has write access.",
    "請先重新檢查本機是否已有寫入權限。",
  ],
  查看插件: ["View plugin", "查看外掛程式"],
  "尚未安装插件。": ["No plugins installed yet.", "尚未安裝外掛程式。"],
  查看内置目录: ["View built-in catalog", "查看內建目錄"],
  "可在内置目录查看插件，或安装外部插件。": [
    "Browse the built-in catalog or install an external plugin.",
    "可瀏覽內建目錄，或安裝外部外掛程式。",
  ],
  待恢复插件包: ["Plugin package needs restoring", "待恢復外掛套件"],
  "正在安装…": ["Installing…", "正在安裝…"],
  "正在卸载…": ["Uninstalling…", "正在解除安裝…"],
  "正在读取…": ["Reading…", "正在讀取…"],
  "正在应用…": ["Applying…", "正在套用…"],
  插件启用状态: ["Plugin enabled state", "外掛程式啟用狀態"],
  "Drive 服务": ["Drive service", "Drive 服務"],
  "Gmail 服务": ["Gmail service", "Gmail 服務"],
  "Drive 写入": ["Drive writes", "Drive 寫入"],
  "Gmail 写入": ["Gmail writes", "Gmail 寫入"],
  文件中的工具白名单: ["Tool allowlist in the file", "檔案中的工具允許清單"],
  本机生效的工具白名单: [
    "Active local tool allowlist",
    "本機生效的工具允許清單",
  ],
  内置工具白名单: ["Built-in tool allowlist", "內建工具允許清單"],
  "此设备需恢复锁定的插件包。": [
    "Restore the pinned plugin package on this device.",
    "請在此裝置還原鎖定的外掛套件。",
  ],
  "需在本机发现并确认允许的工具。": [
    "Discover and confirm allowed tools on this device.",
    "須在本機探索並確認允許的工具。",
  ],
  "需在本机重新检测 Google Workspace 授权。": [
    "Recheck Google Workspace authorization on this device.",
    "須在本機重新檢查 Google Workspace 授權。",
  ],
  "本机缺少 Drive 写入授权。": [
    "This device is not authorized to write to Drive.",
    "本機缺少 Drive 寫入授權。",
  ],
  "本机缺少 Gmail 写入授权。": [
    "This device is not authorized to write to Gmail.",
    "本機缺少 Gmail 寫入授權。",
  ],
  "需在本机设置凭证。": [
    "Set up credentials on this device.",
    "須在本機設定憑證。",
  ],
  "需在本机完成 OAuth 授权。": [
    "Complete OAuth authorization on this device.",
    "須在本機完成 OAuth 授權。",
  ],
  无记录: ["None", "無記錄"],
  本机待恢复: ["Needs restoring on this device", "本機待恢復"],
  本机已安装: ["Installed on this device", "本機已安裝"],
  认证: ["Authentication", "驗證"],
  返回插件: ["Back to plugins", "返回外掛程式"],
  来源与锁定版本: ["Source and locked version", "來源與鎖定版本"],
  "GitHub 仓库": ["GitHub repository", "GitHub 儲存庫"],
  "GitHub 索引": ["GitHub catalog", "GitHub 索引"],
  本地目录: ["Local folder", "本機資料夾"],
  锁定提交: ["Pinned commit", "鎖定提交"],
  内容摘要: ["Content digest", "內容摘要"],
  插件版本: ["Plugin version", "外掛程式版本"],
  声明能力: ["Declared capabilities", "宣告的功能"],
  环境变量声明不受支持: [
    "Unsupported environment declaration",
    "環境變數宣告不受支援",
  ],
  此启动声明不受支持: [
    "Unsupported launch configuration",
    "此啟動宣告不受支援",
  ],
  "不支持旧版 SSE": ["Legacy SSE unsupported", "不支援舊版 SSE"],
  "仅支持 HTTPS 端点": ["HTTPS endpoints only", "僅支援 HTTPS 端點"],
  不加载包内自定义请求头: [
    "Package headers not loaded",
    "不載入套件的自訂標頭",
  ],
  不会启用: ["Will not be enabled", "不會啟用"],
  外部技能: ["External skill", "外部技能"],
  外部插件: ["External plugin", "外部外掛程式"],
  "未声明 MCP 服务或技能。": [
    "No MCP services or skills declared.",
    "未宣告 MCP 服務或技能。",
  ],
  "找不到插件所需的运行器。请安装对应运行器并检查 PATH。": [
    "Plugin runtime not found. Install it and check PATH.",
    "找不到外掛程式所需的執行器。請安裝對應執行器並檢查 PATH。",
  ],
  "启动命令已变化，请重新检查并确认。": [
    "The launch command changed. Check it and confirm again.",
    "啟動命令已變更，請重新檢查並確認。",
  ],
  "插件脚本或工作目录不在安全的安装目录内。": [
    "The plugin script or working folder is outside its managed installation.",
    "外掛程式指令碼或工作目錄不在受管理的安裝目錄內。",
  ],
  "这个市场来源已添加。": [
    "This marketplace source is already added.",
    "此市集來源已新增。",
  ],
  "市场来源已达上限。请先移除不需要的来源。": [
    "Marketplace source limit reached. Remove an unused source first.",
    "市集來源已達上限。請先移除不需要的來源。",
  ],
  "市场来源或条目已变化，请重新打开市场。": [
    "This source or listing changed. Reopen the marketplace.",
    "市集來源或項目已變更，請重新開啟市集。",
  ],
  插件市场: ["Plugin marketplace", "外掛程式市集"],
  市场来源: ["Marketplace source", "市集來源"],
  市场地址: ["Marketplace address", "市集網址"],
  选择市场目录: ["Choose marketplace folder", "選擇市集資料夾"],
  添加来源: ["Add source", "新增來源"],
  刷新来源: ["Refresh source", "重新整理來源"],
  移除来源: ["Remove source", "移除來源"],
  搜索市场插件: ["Search marketplace plugins", "搜尋市集外掛程式"],
  "没有匹配的市场插件。": ["No matching plugins.", "沒有相符的市集外掛程式。"],
  "此市场暂未列出插件。": [
    "This marketplace lists no plugins.",
    "此市集尚未列出外掛程式。",
  ],
  安装外部插件: ["Install external plugin", "安裝外部外掛程式"],
  "先核对来源和声明的能力。预览不会安装插件或启用任何工具。": [
    "Review the source and its capabilities before installation. Preview installs nothing and enables no tools.",
    "先確認來源和宣告的功能。預覽不會安裝外掛程式或啟用任何工具。",
  ],
  "安装时不会运行插件脚本。首次安装默认启用可用的 HTTP 工具，本地服务需另行确认启动。":
    [
      "Installation runs no plugin scripts. New installs enable available HTTP tools by default. Starting local services requires separate confirmation.",
      "安裝時不會執行外掛程式指令碼。首次安裝預設啟用可用的 HTTP 工具，本機服務需另行確認啟動。",
    ],
  预览安装: ["Preview installation", "預覽安裝"],
  确认并修复: ["Confirm and repair", "確認並修復"],
  查看更新: ["View update", "查看更新"],
  待修复: ["Needs repair", "待修復"],
  服务名冲突: ["Service name conflict", "服務名稱衝突"],
  待确认启动命令: ["Review launch command", "待確認啟動命令"],
  部分工具可用: ["Some tools available", "部分工具可用"],
  "请先修复插件包。": [
    "Repair the plugin package first.",
    "請先修復外掛程式套件。",
  ],
  "请检查凭证或重新登录服务。": [
    "Check your credentials or sign in again.",
    "請檢查憑證或重新登入服務。",
  ],
  "请检查本机运行器、环境和启动权限。": [
    "Check the local runner, environment and launch permissions.",
    "請檢查本機執行器、環境和啟動權限。",
  ],
  "服务响应异常，请检查服务状态和 MCP 兼容性。": [
    "Unexpected response. Check the service status and MCP compatibility.",
    "服務回應異常，請檢查服務狀態和 MCP 相容性。",
  ],
  "内容与已登记的版本一致。请核对来源，原有设置将保留。": [
    "The content matches the registered version. Check the source. Your settings will be kept.",
    "內容與已登記的版本一致。請核對來源，原有設定將保留。",
  ],
  确认并安装: ["Confirm and install", "確認並安裝"],
  有更新: ["Update available", "有更新"],
  "此插件已固定在指定提交，不会跟踪更新。": [
    "This plugin is pinned to a specific commit and does not track updates.",
    "此外掛程式已固定在指定提交，不會追蹤更新。",
  ],
  "请先在插件设置中登录 GitHub，再重试。": [
    "Sign in to GitHub in plugin settings, then try again.",
    "請先在外掛程式設定中登入 GitHub，再試一次。",
  ],
  "GitHub 无法访问此仓库。请核对地址、仓库权限，或重新登录。": [
    "GitHub could not access this repository. Check the address and access, or sign in again.",
    "GitHub 無法存取此儲存庫。請核對網址、存取權限，或重新登入。",
  ],
  检查更新: ["Check for updates", "檢查更新"],
  确认并更新: ["Confirm and update", "確認並更新"],
  更新外部插件: ["Update external plugin", "更新外部外掛程式"],
  当前锁定提交: ["Currently pinned commit", "目前鎖定的提交"],
  "比较 GitHub 跟踪版本与当前插件的内容。检查不会更改锁定提交。": [
    "Compare this plugin with the tracked GitHub ref. Checking keeps your pinned commit.",
    "比較 GitHub 追蹤版本與目前外掛程式的內容。檢查不會變更鎖定的提交。",
  ],
  "跟踪版本的插件标识、来源或内容校验不匹配，无法更新。": [
    "Cannot update. The plugin ID, source or content check failed for the tracked ref.",
    "追蹤版本的外掛程式識別碼、來源或內容驗證不符，無法更新。",
  ],
  "跟踪版本与已安装的插件内容相同。": [
    "Plugin content for the tracked ref matches the installed copy.",
    "追蹤版本與已安裝的外掛程式內容相同。",
  ],
  "将替换同名插件，版本未必更高。更新后请重新检查服务连接和工具授权。": [
    "This will replace the plugin with the same ID, possibly with an older version. Review connections and tool permissions after updating.",
    "將替換同名外掛程式，版本未必更高。更新後請重新檢查服務連線和工具授權。",
  ],
  "未能确认插件包已就绪，请检查插件状态。": [
    "Could not confirm the package is ready. Check the plugin status.",
    "無法確認外掛程式套件已就緒，請檢查外掛程式狀態。",
  ],
  "插件已更新。": ["Plugin updated.", "外掛程式已更新。"],
  索引中的插件: ["Plugins in catalog", "索引中的外掛程式"],
  "索引中没有插件。": ["No plugins in this catalog.", "索引中沒有外掛程式。"],
  预览所选插件: ["Preview selected plugin", "預覽選取的外掛程式"],
  选择来源: ["Choose a source", "選擇來源"],
  "请选择包含 plugin.json 的目录。安装时复制受支持的插件内容。": [
    "Choose a folder containing plugin.json. Supported plugin files are copied during installation.",
    "請選擇含有 plugin.json 的資料夾。安裝時會複製支援的外掛程式內容。",
  ],
  "GitHub 仓库 URL": ["GitHub repository URL", "GitHub 儲存庫 URL"],
  "GitHub 索引 URL": ["GitHub catalog URL", "GitHub 索引 URL"],
  选择目录并预览: ["Choose folder and preview", "選擇資料夾並預覽"],
  读取并预览: ["Read and preview", "讀取並預覽"],
  导入配置: ["Import configuration", "匯入設定"],
  导出配置: ["Export configuration", "匯出設定"],
  导入插件配置: ["Import plugin configuration", "匯入外掛程式設定"],
  导出插件配置: ["Export plugin configuration", "匯出外掛程式設定"],
  "配置文件不含密钥、令牌、本机路径或登录记录。": [
    "The configuration file does not include keys, tokens, local paths, or sign-in records.",
    "設定檔不含密鑰、權杖、本機路徑或登入記錄。",
  ],
  导出内容: ["Included in the export", "匯出的內容"],
  "保存插件及其来源、版本、开启状态、选项和已允许的工具。": [
    "Saves plugins, their sources and versions, which are enabled, options, and allowed tools.",
    "儲存外掛程式及其來源、版本、啟用狀態、選項和已允許的工具。",
  ],
  "保存 JSON 文件": ["Save JSON file", "儲存 JSON 檔案"],
  将更改的设置: ["Settings that will change", "將變更的設定"],
  "不会覆盖手动配置的 MCP 服务。工具能否使用仍取决于本机授权和凭证。": [
    "Manual MCP services will not be overwritten. Tool availability still depends on local authorization and credentials.",
    "不會覆寫手動設定的 MCP 服務。工具是否可用仍取決於本機授權與憑證。",
  ],
  当前设置: ["Current settings", "目前設定"],
  导入后: ["After import", "匯入後"],
  "没有需要应用的更改。": ["No changes to apply.", "沒有需要套用的變更。"],
  "选择其他 JSON 文件": ["Choose another JSON file", "選擇其他 JSON 檔案"],
  确认并应用: ["Confirm and apply", "確認並套用"],
  "读取文件后先核对差异，不会立即更改本机设置。": [
    "Review the changes after selecting the file. Nothing is applied immediately.",
    "讀取檔案後先核對差異，不會立即變更本機設定。",
  ],
  "选择 JSON 文件": ["Choose a JSON file", "選擇 JSON 檔案"],
  恢复插件包: ["Restore plugin package", "還原外掛程式套件"],
  "将移除此插件及它自己的工具和技能。手动配置不受影响。": [
    "Removes this plugin and its tools and skills. Manual settings are unaffected.",
    "會移除此外掛程式及它的工具和技能。手動設定不受影響。",
  ],
  "上次确认过，当前尚未启用：": [
    "Previously confirmed, not enabled here:",
    "先前已確認，但目前尚未啟用：",
  ],
  选择允许的工具: ["Select allowed tools", "選擇允許的工具"],
  "工具白名单已保存。": ["Tool allowlist saved.", "已儲存工具允許清單。"],
  "服务没有返回可用工具。": [
    "The service did not return usable tools.",
    "服務未傳回可用工具。",
  ],
  配置服务认证: ["Configure service authentication", "設定服務驗證"],
  "输入 Bearer 令牌": ["Enter bearer token", "輸入 Bearer 權杖"],
  清除凭证: ["Clear credential", "清除憑證"],
  "已导入插件配置。": [
    "Plugin configuration imported.",
    "已匯入外掛程式設定。",
  ],
  "插件配置已保存为 JSON 文件。": [
    "Plugin configuration saved to a JSON file.",
    "外掛程式設定已儲存為 JSON 檔案。",
  ],
  "此预览已过期，请重新读取。": [
    "This preview has expired. Preview it again.",
    "此預覽已過期。請重新預覽。",
  ],
  "文件已存在。请另选一个文件名。": [
    "The file already exists. Choose a different name.",
    "檔案已存在。請選擇其他名稱。",
  ],
  "{item}超限：已发现 {actual}，上限 {limit}。": [
    "{item} exceeds the limit: observed {actual}, limit {limit}.",
    "{item}超限：已發現 {actual}，上限 {limit}。",
  ],
  "单文件大小（字节）": ["Single file size (bytes)", "單檔案大小（位元組）"],
  "插件包总大小（字节）": [
    "Total plugin package size (bytes)",
    "外掛程式包總大小（位元組）",
  ],
  插件包文件数: ["Plugin package file count", "外掛程式包檔案數"],
  已扫描目录条目数: ["Scanned directory entry count", "已掃描目錄項目數"],
  "已读取远端数据大小（字节）": [
    "Observed remote data size (bytes)",
    "已讀取遠端資料大小（位元組）",
  ],
  插件技能数量: ["Plugin skill count", "外掛程式技能數量"],
  "插件包超过来源或大小限制。": [
    "The plugin package exceeds a source or size limit.",
    "外掛程式包超過來源或大小限制。",
  ],
  "JSON 文件超过允许大小。": [
    "The JSON file exceeds the size limit.",
    "JSON 檔案超過大小限制。",
  ],
  "插件或服务的标识冲突。未覆盖现有设置。": [
    "A plugin or service ID conflicts with existing settings. Nothing was overwritten.",
    "外掛程式或服務識別碼與現有設定衝突。沒有覆寫設定。",
  ],
  "未能完成此操作，请重试。": [
    "Could not finish this action. Try again.",
    "無法完成此操作。請再試一次。",
  ],
  图片输入: ["Image input", "圖片輸入"],
  "自动（优先 Responses）": [
    "Automatic (prefer Responses)",
    "自動（優先 Responses）",
  ],
  当前协议: ["Current protocol", "目前協議"],
  允许工具回图: ["Allow images from tools", "允許工具回傳圖片"],
  "仅在确认此 Responses 模型支持工具返回图片时启用。与用户图片输入分开。": [
    "Enable only for Responses models that support images from tools. This is separate from user image input.",
    "僅在確認此 Responses 模型支援工具回傳圖片時啟用。與使用者圖片輸入分開。",
  ],
  "仅在确认此 Anthropic Messages 模型支持工具返回图片时启用。与用户图片输入分开。":
    [
      "Enable only for Anthropic Messages models that support images from tools. This is separate from user image input.",
      "僅在確認此 Anthropic Messages 模型支援工具回傳圖片時啟用。與使用者圖片輸入分開。",
    ],
  启用增量工具声明: [
    "Enable incremental tool declarations",
    "啟用增量工具宣告",
  ],
  "仅确认端点支持 Responses 增量工具声明时开启，否则中途新增工具可能报错或失效。":
    [
      "Enable only if this endpoint supports incremental Responses tool declarations. Otherwise, adding tools mid-conversation may fail.",
      "僅確認端點支援 Responses 增量工具宣告時啟用，否則對話途中新增工具可能失敗或無效。",
    ],
  自动: ["Auto", "自動"],
  开启: ["Enabled", "開啟"],
  关闭: ["Disabled", "關閉"],
  "使用 Google Cloud Console 中绑定服务账号的 API Key。": [
    "Use a Google Cloud Console API key bound to a service account.",
    "使用 Google Cloud Console 中綁定服務帳號的 API Key。",
  ],
  "本机需要先配置应用默认凭据。如果使用 gcloud，可在终端运行：": [
    "Set up Application Default Credentials on this computer first. If you use gcloud, run in your terminal:",
    "本機需要先設定應用程式預設憑據。若使用 gcloud，可在終端機執行：",
  ],
  "Google 模型目录暂不可用。已保存的模型仍保留，可稍后重试或手动添加模型 ID。":
    [
      "Google’s model directory is unavailable. Saved models are retained; retry later or add a model ID manually.",
      "Google 模型目錄暫不可用。已儲存的模型仍保留，可稍後重試或手動新增模型 ID。",
    ],
  "Google 未接受当前凭据。请检查此接入的密钥或标准 ADC。": [
    "Google did not accept these credentials. Check this connection’s key or standard ADC.",
    "Google 未接受目前憑據。請檢查此接入的金鑰或標準 ADC。",
  ],
  "Google 拒绝资源访问。请核对此项目的 IAM 与访问范围。": [
    "Google denied resource access. Check this project’s IAM permissions and access scope.",
    "Google 拒絕資源存取。請核對此專案的 IAM 與存取範圍。",
  ],
  "当前 Google 项目尚未启用所需 API。请核对此接入的项目。": [
    "The required API is not enabled in this Google project. Check this connection’s project.",
    "目前 Google 專案尚未啟用所需 API。請核對此接入的專案。",
  ],
  "Google 项目或计费资格不满足请求。请核对该项目。": [
    "The Google project or billing eligibility does not meet this request. Check the project.",
    "Google 專案或計費資格不符合請求。請核對該專案。",
  ],
  "Google 未找到所选模型或位置。请核对模型 ID 与位置。": [
    "Google could not find the selected model or location. Check the model ID and location.",
    "Google 未找到所選模型或位置。請核對模型 ID 與位置。",
  ],
  "Google 暂时限制了请求或可用资源，请稍后重试。": [
    "Google temporarily limited requests or available resources. Try again later.",
    "Google 暫時限制了請求或可用資源，請稍後重試。",
  ],
  "Google 未接受请求格式。可能涉及协议或签名续接，不应盲目更换凭据。": [
    "Google did not accept the request format. This may involve protocol or signature replay; do not blindly replace credentials.",
    "Google 未接受請求格式。可能涉及協定或簽章續接，不應盲目更換憑據。",
  ],
  "Google 未提供可接受的回复。请检查输入。": [
    "Google did not provide an acceptable response. Check the input.",
    "Google 未提供可接受的回覆。請檢查輸入。",
  ],
  "Google 回复未完整结束，本次未完成。": [
    "The Google response did not finish completely; this operation is incomplete.",
    "Google 回覆未完整結束，本次未完成。",
  ],

  "原模型或接入已被移除。请选择现有接入，历史记录未改动。": [
    "The original model or connection was removed. Choose an existing connection; history is unchanged.",
    "原模型或接入已被移除。請選擇現有接入，歷史記錄未改動。",
  ],
  "资源项目 ID": ["Resource project ID", "資源專案 ID"],
  位置: ["Location", "位置"],
  "使用本机标准 Google ADC。": [
    "Uses local standard Google ADC.",
    "使用本機標準 Google ADC。",
  ],
  "此变更会影响使用该服务的模型配置，请核对后确认。": [
    "This changes all models using the service. Review before confirming.",
    "此變更會影響使用該服務的模型設定，請核對後確認。",
  ],
  "这台电脑暂不支持保存 API Key。已有凭据未改动。": [
    "This computer cannot store an API Key. Existing credentials are unchanged.",
    "這台電腦暫不支援儲存 API Key。既有憑據未改動。",
  ],
  "API 端点已改变，请为新端点设置 API Key，不能沿用原端点的凭据。": [
    "The API endpoint changed. Set a key for the new endpoint; the old credentials cannot be reused.",
    "API 端點已改變，請為新端點設定 API Key，不能沿用原端點的憑據。",
  ],
  "未能保存 API Key。配置未提交，请重试。": [
    "Could not save the API Key. Configuration was not committed. Retry.",
    "未能儲存 API Key。設定未提交，請重試。",
  ],
  "没有可恢复的有效备份。当前文件未被覆盖。": [
    "No valid backup is available. The current file was not overwritten.",
    "沒有可還原的有效備份。目前檔案未被覆寫。",
  ],
  "API 端点不符合连接要求。远程服务请使用 HTTPS，本机 HTTP 使用 127.0.0.1 或 [::1]。":
    [
      "Use HTTPS for remote endpoints; local HTTP must use 127.0.0.1 or [::1].",
      "API 端點不符合連線要求。遠端服務請使用 HTTPS，本機 HTTP 使用 127.0.0.1 或 [::1]。",
    ],
  "此模型已不可用，请重新读取配置。": [
    "This model is no longer available. Reload the configuration.",
    "此模型已不可用，請重新讀取設定。",
  ],
  "未能准备测试凭据，请核对连接设置。": [
    "Could not prepare test credentials. Check the connection settings.",
    "未能準備測試憑據，請核對連線設定。",
  ],
  "连接检查未通过，请核对 API 端点、协议、模型 ID 和凭据。": [
    "Connection check failed. Check the endpoint, protocol, model ID and credentials.",
    "連線檢查未通過，請核對 API 端點、協定、模型 ID 和憑據。",
  ],
  "配置已在其他客户端更新。草稿仍保留，请读取最新配置、核对后重试。": [
    "Another client changed the configuration. Your draft is preserved. Reload, review and retry.",
    "設定已在其他用戶端更新。草稿仍保留，請讀取最新設定、核對後重試。",
  ],
  "已取消，未提交更改。": [
    "Cancelled. No changes committed.",
    "已取消，未提交變更。",
  ],
  "另一项模型设置操作正在进行，请稍后重试。": [
    "Another model settings operation is in progress. Retry later.",
    "另一項模型設定操作正在進行，請稍後重試。",
  ],
  "此位置的配置受保护，不能从桌面写入。": [
    "Configuration at this location is protected and cannot be changed from Desktop.",
    "此位置的設定受保護，不能從桌面寫入。",
  ],
  "暂时无法读取配置，原文件未改动。": [
    "Cannot read the configuration. The original file is unchanged.",
    "暫時無法讀取設定，原檔案未改動。",
  ],
  "模型列表读取失败。已保存的凭据未改动，可直接重试。": [
    "Could not load models. Saved credentials are unchanged. Retry.",
    "模型清單讀取失敗。已儲存的憑據未改動，可直接重試。",
  ],
  "模型列表读取超时。已保存的凭据未改动，可直接重试。": [
    "Loading models timed out. Saved credentials are unchanged. Retry.",
    "模型清單讀取逾時。已儲存的憑據未改動，可直接重試。",
  ],
  "刷新目录所需的凭据不可用，已保存的服务未改动。": [
    "Catalog credentials are unavailable. The saved service is unchanged.",
    "重新整理目錄所需的憑據不可用，已儲存的服務未改動。",
  ],
  "未能断开此 ChatGPT 账号。请重新读取账号状态后重试。": [
    "Could not disconnect this ChatGPT account. Reload account status and retry.",
    "未能中斷此 ChatGPT 帳號。請重新讀取帳號狀態後重試。",
  ],
  "操作未完成，请重试。": [
    "The operation did not finish. Retry.",
    "操作未完成，請重試。",
  ],
  "API Key 已保存。可在「模型」页刷新模型列表。": [
    "API Key saved. Refresh the list on the Models page.",
    "API Key 已儲存。可在「模型」頁重新整理模型清單。",
  ],
  "服务配置已保存。": ["Service settings saved.", "服務設定已儲存。"],
  "API 端点": ["API endpoint", "API 端點"],
  凭据: ["Credentials", "憑據"],
  保留已有凭据: ["Keep existing credentials", "保留既有憑據"],
  "设置 API Key": ["Set API Key", "設定 API Key"],
  "保留已有环境变量凭据。若需替换，请选择「设置 API Key」。": [
    "Keep the existing environment-variable credentials. Choose Set API Key to replace them.",
    "保留既有環境變數憑據。若需取代，請選擇「設定 API Key」。",
  ],
  "处理中…": ["Working…", "處理中…"],
  保存新密钥: ["Save new key", "儲存新金鑰"],
  连接服务: ["Connect service", "連接服務"],
  保存连接设置: ["Save connection settings", "儲存連線設定"],
  "服务配置已在其他客户端更新，草稿仍保留。": [
    "Another client updated this service. Your draft is preserved.",
    "服務設定已在其他用戶端更新，草稿仍保留。",
  ],
  "原服务已不可编辑，请返回列表重新开始。": [
    "This service can no longer be edited. Return to the list.",
    "原服務已不可編輯，請返回清單重新開始。",
  ],
  "设置已更新，其他草稿仍保留；请重新输入 API Key 后保存。": [
    "Settings updated; other draft fields are preserved. Re-enter the API Key before saving.",
    "設定已更新，其他草稿仍保留；請重新輸入 API Key 後儲存。",
  ],
  "已读取最新配置，请核对草稿后再次保存。": [
    "Latest settings loaded. Review the draft before saving again.",
    "已讀取最新設定，請核對草稿後再次儲存。",
  ],
  读取最新配置并保留草稿: [
    "Reload settings and keep draft",
    "讀取最新設定並保留草稿",
  ],
  添加自定义服务: ["Add custom service", "新增自訂服務"],
  "自定义服务已添加。": ["Custom service added.", "自訂服務已新增。"],
  名称: ["Name", "名稱"],
  协议: ["Protocol", "協定"],
  方言: ["Dialect", "方言"],
  "通用 Chat Completions": [
    "Generic Chat Completions",
    "通用 Chat Completions",
  ],
  "模型 ID": ["Model ID", "模型 ID"],
  "填写有效 API 端点后可输入": [
    "Enter a valid API endpoint first",
    "填寫有效 API 端點後可輸入",
  ],
  "原草稿密钥已清除。请重新输入 API Key，或明确选择不使用。": [
    "The draft key was cleared. Re-enter it or explicitly choose not to use one.",
    "原草稿金鑰已清除。請重新輸入 API Key，或明確選擇不使用。",
  ],
  "不使用 API Key": ["No API Key", "不使用 API Key"],
  "声明服务支持的思考等级（可选）": [
    "Supported reasoning levels (optional)",
    "宣告服務支援的思考等級（選填）",
  ],
  "上下文窗口（tokens，可选）": [
    "Context window (tokens, optional)",
    "上下文視窗（tokens，選填）",
  ],
  "最大输出（tokens，可选）": [
    "Max output (tokens, optional)",
    "最大輸出（tokens，選填）",
  ],
  "设置已更新，其他草稿仍保留；请重新输入 API Key 后添加。": [
    "Settings updated; other draft fields are preserved. Re-enter the API Key before adding.",
    "設定已更新，其他草稿仍保留；請重新輸入 API Key 後新增。",
  ],
  "已读取最新配置，请核对草稿后再次添加。": [
    "Latest settings loaded. Review the draft before adding again.",
    "已讀取最新設定，請核對草稿後再次新增。",
  ],
  "草稿连接检查通过，尚未保存。": [
    "Draft connection check passed. Not saved yet.",
    "草稿連線檢查通過，尚未儲存。",
  ],
  检查草稿连接: ["Check draft connection", "檢查草稿連線"],
  取消: ["Cancel", "取消"],
  添加服务: ["Add service", "新增服務"],
  编辑模型: ["Edit model", "編輯模型"],
  添加模型: ["Add model", "新增模型"],
  "模型配置已保存。": ["Model settings saved.", "模型設定已儲存。"],
  "模型已添加。": ["Model added.", "模型已新增。"],
  "· 手动模型配置。保存不会测试连接。": [
    "· Manual model settings. Saving does not test the connection.",
    "· 手動模型設定。儲存不會測試連線。",
  ],
  "显示名称（可选）": ["Display name (optional)", "顯示名稱（選填）"],
  "声明模型支持的思考等级（可选）": [
    "Supported model reasoning levels (optional)",
    "宣告模型支援的思考等級（選填）",
  ],
  设为共享默认模型: ["Set as shared default model", "設為共用預設模型"],
  "原服务或模型已不存在，请从最新列表重新开始。": [
    "The original service or model no longer exists. Start from the latest list.",
    "原服務或模型已不存在，請從最新清單重新開始。",
  ],
  "已读取最新配置，草稿仍保留。核对后再次保存。": [
    "Latest settings loaded; the draft is preserved. Review before saving again.",
    "已讀取最新設定，草稿仍保留。核對後再次儲存。",
  ],
  保存模型: ["Save model", "儲存模型"],
  上次更新: ["Last updated", "上次更新"],
  "刷新模型：": ["Refresh models: ", "重新整理模型："],
  "正在刷新模型…": ["Refreshing models…", "正在重新整理模型…"],
  刷新模型: ["Refresh models", "重新整理模型"],
  "模型目录更新失败。": [
    "Could not update the model catalog.",
    "模型目錄更新失敗。",
  ],
  使用自动预算: ["Use automatic budget", "使用自動預算"],
  "根据模型容量自动设置上下文上限与压缩阈值。": [
    "Automatically set context limit and compaction threshold based on model capacity.",
    "根據模型容量自動設定上下文上限與壓縮閾值。",
  ],
  自动预算: ["Automatic budget", "自動預算"],
  "编辑模型：": ["Edit model: ", "編輯模型："],
  编辑: ["Edit", "編輯"],
  "测试模型：": ["Test model: ", "測試模型："],
  测试模型: ["Test model", "測試模型"],
  "在模型选择中显示 ": ["Show in model picker: ", "在模型選擇中顯示 "],
  "暂无模型。": ["No models yet.", "暫無模型。"],
  "服务已断开。": ["Service disconnected.", "服務已中斷。"],
  "接入可见性已更新。": ["Service visibility updated.", "服務可見性已更新。"],
  "服务已移除。": ["Service removed.", "服務已移除。"],
  "账号已断开。": ["Account disconnected.", "帳號已中斷。"],
  "本地已断开，远端撤销尚未确认。": [
    "Disconnected locally; remote revocation is not confirmed.",
    "本機已中斷，遠端撤銷尚未確認。",
  ],
  "模型列表已刷新。": ["Model list refreshed.", "模型清單已重新整理。"],
  已隐藏: ["Hidden", "已隱藏"],
  断开: ["Disconnect", "中斷"],
  更换密钥: ["Replace key", "更換金鑰"],
  连接: ["Connect", "連接"],
  显示此服务: ["Show service", "顯示此服務"],
  "正在读取模型列表…": ["Loading models…", "正在讀取模型清單…"],
  环境变量已接入: ["Environment variable configured", "環境變數已接入"],
  密钥已保存: ["Key saved", "金鑰已儲存"],
  "· 模型列表读取失败": ["· Could not load models", "· 模型清單讀取失敗"],
  重试: ["Retry", "重試"],
  隐藏此服务: ["Hide service", "隱藏此服務"],
  移除此服务: ["Remove service", "移除此服務"],
  "同时移除该服务下的模型配置。历史对话会保留。": [
    "This also removes the service's model configurations. Conversation history is kept.",
    "同時移除該服務下的模型設定。歷史對話會保留。",
  ],
  确认移除服务: ["Confirm removal", "確認移除服務"],
  "断开会清除本地授权并尝试撤销远端授权。模型配置和会话历史会保留。": [
    "Disconnecting removes local authorization and attempts remote revocation. Model settings and history are kept.",
    "中斷會清除本機授權並嘗試撤銷遠端授權。模型設定和對話歷史會保留。",
  ],
  "有 ": ["After disconnecting, ", "有 "],
  " 项模型配置将暂时不可用。重新连接后可继续使用。": [
    " model configurations will be unavailable until you reconnect.",
    " 項模型設定將暫時不可用。重新連接後可繼續使用。",
  ],
  "断开后仍可重新连接此服务。": [
    "You can reconnect to this service later.",
    "中斷後仍可重新連接此服務。",
  ],
  确认断开: ["Confirm disconnect", "確認中斷"],
  "‹ 返回设置": ["‹ Back to settings", "‹ 返回設定"],
  "正在读取模型与接入…": [
    "Loading models and providers…",
    "正在讀取模型與接入…",
  ],
  "暂时无法读取模型配置。": [
    "Could not read model settings.",
    "暫時無法讀取模型設定。",
  ],
  重新读取: ["Reload", "重新讀取"],
  "当前配置无法读取，不会用空白文件覆盖它。": [
    "Cannot read the current configuration. It will not be overwritten with a blank file.",
    "目前設定無法讀取，不會用空白檔案覆寫它。",
  ],
  "已恢复最近有效配置。": [
    "Last valid configuration restored.",
    "已還原最近有效設定。",
  ],
  恢复最近有效配置: ["Restore last valid configuration", "還原最近有效設定"],
  模型与服务分类: ["Models and services", "模型與服務分類"],
  模型: ["Models", "模型"],
  服务: ["Services", "服務"],
  搜索模型: ["Search models", "搜尋模型"],
  "搜索模型…": ["Search models…", "搜尋模型…"],
  "这次测试已收到有效回复。设置和对话记录未改动。": [
    "The test received a valid response. Settings and history are unchanged.",
    "這次測試已收到有效回覆。設定和對話記錄未改動。",
  ],
  "已采用自动预算。当前运行中的会话不重建。": [
    "Automatic budget adopted. Running conversations were not rebuilt.",
    "已採用自動預算。目前執行中的對話不重建。",
  ],
  "没有匹配的模型。": ["No matching models.", "沒有符合的模型。"],
  "接入服务后，可用模型会显示在这里。": [
    "Available models appear here after you connect a service.",
    "接入服務後，可用模型會顯示在這裡。",
  ],
  已连接: ["Connected", "已連接"],
  "还没有已连接的服务。": [
    "No connected services yet.",
    "還沒有已連接的服務。",
  ],
  可连接: ["Available to connect", "可連接"],
  "HTTP 401：认证失败，请核对密钥与 API 端点。": [
    "HTTP 401: Authentication failed. Check the key and API endpoint.",
    "HTTP 401：驗證失敗，請核對金鑰與 API 端點。",
  ],
  "HTTP 402：服务拒绝了请求，请检查账户计费或套餐状态。": [
    "HTTP 402: Request declined. Check account billing or plan status.",
    "HTTP 402：服務拒絕了請求，請檢查帳戶計費或方案狀態。",
  ],
  "HTTP 403：访问被拒绝，请核对账户权限、资源访问范围与 API 端点。": [
    "HTTP 403: Access denied. Check account permissions, resource access and the API endpoint.",
    "HTTP 403：存取遭拒，請核對帳戶權限、資源存取範圍與 API 端點。",
  ],
  "HTTP 429：请求受限，请检查服务限额后重试。": [
    "HTTP 429: Request limited. Check service limits and retry.",
    "HTTP 429：請求受限，請檢查服務限額後重試。",
  ],
  "HTTP 307：端点返回重定向，请核对 API 地址。": [
    "HTTP 307: Endpoint redirected. Check the API address.",
    "HTTP 307：端點回傳重新導向，請核對 API 位址。",
  ],
  "服务端错误，请稍后重试。": [
    "Service error. Try again later.",
    "服務端錯誤，請稍後重試。",
  ],
  "请求超时，请检查网络和服务状态后重试。": [
    "Request timed out. Check the network and service status, then retry.",
    "請求逾時，請檢查網路和服務狀態後重試。",
  ],
  "连接未完成，请检查网络和 API 端点后重试。": [
    "Connection failed. Check the network and API endpoint, then retry.",
    "連線未完成，請檢查網路和 API 端點後重試。",
  ],
  "代理配置无效，请检查系统代理或环境代理设置。": [
    "Invalid proxy configuration. Check system or environment proxy settings.",
    "代理設定無效，請檢查系統代理或環境代理設定。",
  ],
  "当前不支持自动代理配置，请使用受支持的系统、手动代理或直连设置。": [
    "Automatic proxy configuration is not supported. Use supported system, manual proxy or direct settings.",
    "目前不支援自動代理設定，請使用受支援的系統、手動代理或直接連線設定。",
  ],
  "代理发现或连接失败，请检查代理是否可用后重试。": [
    "Proxy discovery or connection failed. Check proxy availability and try again.",
    "代理探索或連線失敗，請檢查代理是否可用後重試。",
  ],
  "认证失败，请核对凭据与 API 端点。": [
    "Authentication failed. Check credentials and the API endpoint.",
    "驗證失敗，請核對憑據與 API 端點。",
  ],
  "请求受限，请检查服务限额后重试。": [
    "Request limited. Check service limits and retry.",
    "請求受限，請檢查服務限額後重試。",
  ],
  "请求被拒绝，请核对 API 端点、协议和模型设置。": [
    "Request rejected. Check the API endpoint, protocol and model settings.",
    "請求遭拒，請核對 API 端點、協定和模型設定。",
  ],
  "返回格式不符合所选接口，请核对 API 端点与协议。": [
    "The response did not match the selected API. Check the endpoint and protocol.",
    "回傳格式不符合所選介面，請核對 API 端點與協定。",
  ],
  "服务暂时不可用，请检查服务状态后重试。": [
    "Service unavailable. Check its status and retry.",
    "服務暫時無法使用，請檢查服務狀態後重試。",
  ],
  "已收到模型回复，但未通过本次测试；请核对模型与协议。": [
    "A model response was received but did not pass this test. Check the model and protocol.",
    "已收到模型回覆，但未通過本次測試；請核對模型與協定。",
  ],
  "检查已取消。": ["Check cancelled.", "檢查已取消。"],
  "HTTP 404：未找到模型目录，请核对 API 基址；这不代表模型调用不可用。": [
    "HTTP 404: Model catalog not found. Check the API base URL; this does not imply generation is unavailable.",
    "HTTP 404：找不到模型目錄，請核對 API 基址；這不代表模型呼叫無法使用。",
  ],
  "HTTP 404：未找到请求资源，请核对 API 端点、协议和模型 ID。": [
    "HTTP 404: Resource not found. Check the API endpoint, protocol and model ID.",
    "HTTP 404：找不到請求資源，請核對 API 端點、協定和模型 ID。",
  ],
  "上次模型列表读取失败：": [
    "Last model list request failed: ",
    "上次模型列表讀取失敗：",
  ],
  已配置的服务: ["Configured services", "已設定的服務"],
  "还没有已配置的服务。": ["No configured services yet.", "尚未設定服務。"],
  可用服务: ["Available services", "可用服務"],
  "还没有可用的服务。": ["No available services yet.", "還沒有可用的服務。"],
  "已保存的服务和模型未改动，可直接重试。": [
    "Saved services and models were kept. You can retry.",
    "已儲存的服務和模型未改動，可直接重試。",
  ],
  "本次连接检查未完成，请核对 API 端点、协议、模型 ID 和凭据后重试。": [
    "This connection check did not complete. Check the API endpoint, protocol, model ID and credentials, then retry.",
    "本次連線檢查未完成，請核對 API 端點、協定、模型 ID 和憑據後重試。",
  ],
  需要处理: ["Needs attention", "需要處理"],
  "已断开，可重新连接": ["Disconnected; can reconnect", "已中斷，可重新連接"],
  当前进程缺少环境变量凭据: [
    "Environment credential missing in this process",
    "目前程序缺少環境變數憑據",
  ],
  "此平台暂不支持读取已保存的 API Key": [
    "Saved API Keys cannot be read on this platform",
    "此平台暫不支援讀取已儲存的 API Key",
  ],
  请检查服务连接配置: [
    "Check this service's connection settings",
    "請檢查服務連線設定",
  ],
  环境变量接入: ["Environment connection", "環境變數連線"],
  已配置凭据: ["Credential configured", "已設定憑據"],
  移除本地配置: ["Remove local configuration", "移除本機設定"],
  确认移除本地配置: [
    "Confirm removal of local configuration",
    "確認移除本機設定",
  ],
  "移除保存的服务及关联模型配置，保留对话历史。仍可重新连接此内置服务。": [
    "Removes the saved service and its model settings. History remains, and this built-in provider can be reconnected.",
    "移除儲存的服務及相關模型設定，保留對話歷史。仍可重新連接此內建服務。",
  ],
  "服务的本地配置已移除。": [
    "Local service configuration removed.",
    "服務的本機設定已移除。",
  ],
  "服务配置已移除，但相关缓存或偏好未能清理。": [
    "Service configuration removed, but its cache or preferences could not be cleared.",
    "服務設定已移除，但相關快取或偏好未能清理。",
  ],
  模型与接入: ["Models and providers", "模型與接入"],
  "模型和凭据与此电脑的 Clew 终端共用。": [
    "Models and credentials are shared with Clew Terminal on this computer.",
    "模型和憑據與此電腦的 Clew 終端共用。",
  ],
  "打开会话后可查看实际的 MCP 工具目录状态。": [
    "Open a conversation to inspect its actual MCP tool catalog status.",
    "開啟對話後可查看實際的 MCP 工具目錄狀態。",
  ],
  "当前会话没有启用的 MCP 服务。": [
    "No MCP servers are enabled for this conversation.",
    "目前對話沒有啟用的 MCP 服務。",
  ],
  "当前会话将在下一轮尝试加载已保存的配置。": [
    "This conversation will try the saved configuration on its next turn.",
    "目前對話將在下一輪嘗試載入已儲存的設定。",
  ],
  "当前会话正在刷新 MCP 工具目录。": [
    "Refreshing this conversation's MCP catalog.",
    "目前對話正在重新整理 MCP 工具目錄。",
  ],
  "当前会话已连接 MCP 服务并更新工具目录。": [
    "This conversation connected to MCP and updated its catalog.",
    "目前對話已連接 MCP 服務並更新工具目錄。",
  ],
  "当前会话无法读取有效的 MCP 配置。": [
    "This conversation cannot read a valid MCP configuration.",
    "目前對話無法讀取有效的 MCP 設定。",
  ],
  "当前会话无法确认旧 MCP 进程已退出。": [
    "This conversation cannot confirm the old MCP process exited.",
    "目前對話無法確認舊 MCP 程序已退出。",
  ],
  "当前会话未能刷新 MCP 工具目录。": [
    "Could not refresh this conversation's MCP catalog.",
    "目前對話未能重新整理 MCP 工具目錄。",
  ],
  "尚未确认当前会话的 MCP 工具目录状态。": [
    "This conversation's MCP catalog status is not yet confirmed.",
    "尚未確認目前對話的 MCP 工具目錄狀態。",
  ],
  "该服务名称已登记。": [
    "That server name is already registered.",
    "該服務名稱已登記。",
  ],
  "配置格式无效。请核对名称、传输参数或工具选择后再试。": [
    "Invalid configuration. Check the name, transport or tool selection.",
    "設定格式無效。請核對名稱、傳輸參數或工具選擇後再試。",
  ],
  "请先停用服务，再移除最后一项许可。": [
    "Disable the server before removing its last permission.",
    "請先停用服務，再移除最後一項許可。",
  ],
  "至少需要一项许可：选择工具，或允许服务声明的资源。": [
    "Allow at least one tool or the resources declared by this server.",
    "至少需要一項許可：選擇工具，或允許服務宣告的資源。",
  ],
  "本机共享配置无效，无法在这里覆盖。请核对配置文件。": [
    "The shared local configuration is invalid and cannot be overwritten here. Check the file.",
    "本機共用設定無效，無法在此覆寫。請核對設定檔。",
  ],
  "无法读取工作区的有效权限，本次没有连接。": [
    "Workspace permissions could not be read. No connection was made.",
    "無法讀取工作區的有效權限，本次沒有連接。",
  ],
  "该服务已不存在，请重新打开 MCP 服务设置。": [
    "This server no longer exists. Reopen MCP settings.",
    "該服務已不存在，請重新開啟 MCP 服務設定。",
  ],
  "配置或检查正被使用，请稍后重试。": [
    "Configuration or a check is busy. Retry later.",
    "設定或檢查正被使用，請稍後重試。",
  ],
  "等待授权超时，可重试。": [
    "Authorization timed out. Retry.",
    "等待授權逾時，可重試。",
  ],
  "服务方未批准授权，可重试。": [
    "The server did not approve authorization. Retry.",
    "服務方未批准授權，可重試。",
  ],
  "此服务已有本机授权。请重新打开此页以刷新状态。": [
    "This server already has local authorization. Reopen this page to reload status.",
    "此服務已有本機授權。請重新開啟此頁以重新整理狀態。",
  ],
  "OAuth 配置无效，请核对 HTTPS 服务地址、发行者及公共客户端 ID。": [
    "Invalid OAuth configuration. Check the HTTPS endpoint, issuer and public client ID.",
    "OAuth 設定無效，請核對 HTTPS 服務位址、發行者及公共用戶端 ID。",
  ],
  "未能完成 OAuth 授权，可重试。": [
    "Could not finish OAuth authorization. Retry.",
    "未能完成 OAuth 授權，可重試。",
  ],
  "未能移除本机授权，可重试。": [
    "Could not remove local authorization. Retry.",
    "未能移除本機授權，可重試。",
  ],
  "无法读取本机 MCP 配置。": [
    "Could not read local MCP configuration.",
    "無法讀取本機 MCP 設定。",
  ],
  "未能完成检查，请重试。": [
    "Could not finish the check. Retry.",
    "未能完成檢查，請重試。",
  ],
  "未能保存更改，请重试。": [
    "Could not save changes. Retry.",
    "未能儲存變更，請重試。",
  ],
  未能确认连接或进程已清理: [
    "Connection or process cleanup is unconfirmed",
    "未能確認連接或程序已清理",
  ],
  上次检查通过: ["Last check passed", "上次檢查通過"],
  上次检查未通过: ["Last check failed", "上次檢查未通過"],
  当前权限不允许检查: [
    "Current permissions disallow this check",
    "目前權限不允許檢查",
  ],
  "需要 OAuth 授权": ["OAuth authorization required", "需要 OAuth 授權"],
  当前授权范围不足: [
    "Current authorization scope is insufficient",
    "目前授權範圍不足",
  ],
  当前平台不支持检查: [
    "Check unsupported on this platform",
    "目前平台不支援檢查",
  ],
  上次检查已取消: ["Last check cancelled", "上次檢查已取消"],
  "此平台不支持运行该传输。": [
    "This transport cannot run on this platform.",
    "此平台不支援執行該傳輸。",
  ],
  "服务需要 OAuth 授权。请核对本机授权，再重新检查。": [
    "The server requires OAuth. Check local authorization and run the check again.",
    "服務需要 OAuth 授權。請核對本機授權，再重新檢查。",
  ],
  "服务拒绝了当前授权范围，未获得工具目录。": [
    "The server rejected the authorization scope. No tool catalog was obtained.",
    "服務拒絕了目前授權範圍，未取得工具目錄。",
  ],
  "检查已取消，没有更改配置。": [
    "Check cancelled. No configuration changes.",
    "檢查已取消，沒有變更設定。",
  ],
  "正在取消授权…": ["Cancelling authorization…", "正在取消授權…"],
  "正在授权…": ["Authorizing…", "正在授權…"],
  尚未授权: ["Not authorized", "尚未授權"],
  本机已授权: ["Authorized locally", "本機已授權"],
  需要重新授权: ["Reauthorization required", "需要重新授權"],
  本机授权状态不可用: [
    "Local authorization status unavailable",
    "本機授權狀態不可用",
  ],
  "正在取消…": ["Cancelling…", "正在取消…"],
  取消授权: ["Cancel authorization", "取消授權"],
  重新授权: ["Reauthorize", "重新授權"],
  授权: ["Authorize", "授權"],
  请先从工作台打开工作区: [
    "Open a workspace from the workbench first",
    "請先從工作台開啟工作區",
  ],
  移除: ["Remove", "移除"],
  添加: ["Add", "新增"],
  "请输入完整的 URL。": ["Enter a complete URL.", "請輸入完整 URL。"],
  "请填写直连 URL，不含用户名、密码、查询参数或片段。": [
    "Enter a direct URL without username, password, query or fragment.",
    "請填寫直連 URL，不含使用者名稱、密碼、查詢參數或片段。",
  ],
  "OAuth 服务需要 HTTPS 地址。": [
    "OAuth servers require HTTPS.",
    "OAuth 服務需要 HTTPS 位址。",
  ],
  "填写公共客户端 ID 时，也需要填写发行者（Issuer）。": [
    "A public client ID also requires an issuer.",
    "填寫公共用戶端 ID 時，也需要填寫發行者（Issuer）。",
  ],
  "环境变量请逐项填写名称，不填等号或值。": [
    "Enter environment variable names individually, without equals signs or values.",
    "環境變數請逐項填寫名稱，不填等號或值。",
  ],
  替换服务连接配置: ["Replace server connection", "取代服務連線設定"],
  "添加 MCP 服务": ["Add MCP server", "新增 MCP 服務"],
  "请完整填写新的连接配置。更改地址、认证方式或启动参数会停用服务，并清除原工具选择。":
    [
      "Enter the full new connection configuration. Changing address, authentication or launch arguments disables the server and clears tool selection.",
      "請完整填寫新的連線設定。變更位址、認證方式或啟動參數會停用服務，並清除原工具選擇。",
    ],
  服务名称: ["Server name", "服務名稱"],
  "最多 32 个字符；以字母或数字开头，可含 . _ -": [
    "Up to 32 characters; starts with a letter or number. Allows . _ -",
    "最多 32 個字元；以字母或數字開頭，可含 . _ -",
  ],
  类型: ["Type", "類型"],
  "OAuth 服务使用 HTTPS。": [
    "OAuth servers use HTTPS.",
    "OAuth 服務使用 HTTPS。",
  ],
  "使用 HTTPS；仅本机环回地址可用 HTTP。": [
    "Use HTTPS; HTTP is allowed only for loopback addresses.",
    "使用 HTTPS；僅本機環回位址可用 HTTP。",
  ],
  "不填认证信息。": ["Do not include authentication data.", "不填認證資訊。"],
  认证方式: ["Authentication", "認證方式"],
  无认证: ["None", "無認證"],
  "OAuth 高级选项": ["Advanced OAuth options", "OAuth 進階選項"],
  "发行者（Issuer，可选）": ["Issuer (optional)", "發行者（Issuer，選填）"],
  "公共客户端 ID（可选）": [
    "Public client ID (optional)",
    "公共用戶端 ID（選填）",
  ],
  "留空使用自动注册。使用预注册的公共客户端时，须同时填写发行者，不填写客户端密钥。":
    [
      "Leave blank for automatic registration. A pre-registered public client also requires an issuer. Do not enter a client secret.",
      "留空使用自動註冊。使用預先註冊的公共用戶端時，須同時填寫發行者，不填寫用戶端密鑰。",
    ],
  启动命令: ["Launch command", "啟動命令"],
  "受信任的本机可执行文件绝对路径。不经过 Shell。": [
    "Absolute path to a trusted local executable. Does not run through a shell.",
    "受信任的本機可執行檔絕對路徑。不經過 Shell。",
  ],
  "参数（可选）": ["Arguments (optional)", "參數（選填）"],
  参数: ["Arguments", "參數"],
  "每项按原样传给程序，不按空格拆分。": [
    "Each item is passed as-is, not split by spaces.",
    "每項按原樣傳給程式，不依空格分割。",
  ],
  "环境变量传递（可选）": [
    "Forward environment variables (optional)",
    "環境變數傳遞（選填）",
  ],
  环境变量名称: ["Environment variable name", "環境變數名稱"],
  "只填写要传递的名称，不存值；请勿把凭据写进命令参数。": [
    "Names only; values are not stored. Do not put credentials in command arguments.",
    "只填寫要傳遞的名稱，不儲存值；請勿把憑據寫進命令參數。",
  ],
  "工作目录（可选）": ["Working directory (optional)", "工作目錄（選填）"],
  "相对工作区的目录；留空使用工作区。": [
    "Workspace-relative path; leave blank to use the workspace.",
    "相對工作區的目錄；留空使用工作區。",
  ],
  "正在保存…": ["Saving…", "正在儲存…"],
  保存: ["Save", "儲存"],
  替换启动配置: ["Replace launch configuration", "取代啟動設定"],
  替换连接地址: ["Replace connection address", "取代連接位址"],
  "本机 OAuth 授权": ["Local OAuth authorization", "本機 OAuth 授權"],
  "请在系统浏览器完成授权，或在这里取消。": [
    "Complete authorization in your system browser, or cancel here.",
    "請在系統瀏覽器完成授權，或在此取消。",
  ],
  "授权已存于本机，不代表服务已连接。": [
    "Authorization is stored locally; this does not mean the server is connected.",
    "授權已存於本機，不代表服務已連接。",
  ],
  "授权不调用工具，也不启用服务。": [
    "Authorization does not call tools or enable the server.",
    "授權不呼叫工具，也不啟用服務。",
  ],
  "移除 ": ["Remove ", "移除 "],
  " 的本机授权": ["'s local authorization", " 的本機授權"],
  移除本机授权: ["Remove local authorization", "移除本機授權"],
  检查与工具: ["Check and tools", "檢查與工具"],
  "正在检查连接…": ["Checking connection…", "正在檢查連接…"],
  "检查只核对服务声明和工具目录，不调用工具、不访问资源。": [
    "Checks only server declarations and the tool catalog. Does not call tools or access resources.",
    "檢查只核對服務宣告和工具目錄，不呼叫工具、不存取資源。",
  ],
  "检查中…": ["Checking…", "檢查中…"],
  检查连接: ["Check connection", "檢查連接"],
  "，没有发现工具。": ["; no tools found.", "，沒有發現工具。"],
  允许的工具: ["Allowed tools", "允許的工具"],
  工具名称重复: ["Duplicate tool name", "工具名稱重複"],
  不支持的工具参数结构: [
    "Unsupported tool parameter schema",
    "不支援的工具參數結構",
  ],
  本次未发现: ["Not found in this check", "本次未發現"],
  "已保存，未经本次检查": [
    "Saved, not checked this time",
    "已儲存，未經本次檢查",
  ],
  "请先停用服务，再清空最后的工具许可。": [
    "Disable the server before clearing its last tool permission.",
    "請先停用服務，再清空最後的工具許可。",
  ],
  "已选 ": ["Selected ", "已選 "],
  "。调用时按会话权限和工具规则处理。": [
    ". Calls follow conversation permissions and tool rules.",
    "。呼叫時依對話權限和工具規則處理。",
  ],
  允许会话访问资源: ["Allow conversation resource access", "允許對話存取資源"],
  "服务声明了资源能力。": [
    "Server declares resource support.",
    "服務宣告了資源能力。",
  ],
  "服务未声明资源能力。": [
    "Server does not declare resource support.",
    "服務未宣告資源能力。",
  ],
  "请先停用服务，再关闭最后的资源许可。": [
    "Disable the server before removing its last resource permission.",
    "請先停用服務，再關閉最後的資源許可。",
  ],
  "在新建或重新打开会话时生效。列出和读取资源仍需分别批准。": [
    "Applies to new or reopened conversations. Listing and reading resources still require separate approval.",
    "在新建或重新開啟對話時生效。列出和讀取資源仍需分別批准。",
  ],
  "移除「": ["Remove “", "移除「"],
  "」的共享登记及工具选择。不删除本机程序或会话。": [
    "” and its tool selection from shared configuration. Local programs and conversations are not deleted.",
    "」的共用登記及工具選擇。不刪除本機程式或對話。",
  ],
  确认移除: ["Confirm removal", "確認移除"],
  移除服务: ["Remove server", "移除服務"],
  保存工具: ["Save tools", "儲存工具"],
  "已取消授权。": ["Authorization cancelled.", "已取消授權。"],
  "共享配置已更改，已重新读取。请核对后再操作。": [
    "Shared configuration changed and was reloaded. Review before continuing.",
    "共用設定已變更，已重新讀取。請核對後再操作。",
  ],
  "配置已保存。": ["Configuration saved.", "設定已儲存。"],
  "未能取消授权。你可以重试取消。": [
    "Could not cancel authorization. You can retry cancellation.",
    "未能取消授權。你可以重試取消。",
  ],
  "已移除本机授权。未登出服务网站。": [
    "Local authorization removed. You were not signed out of the server website.",
    "已移除本機授權。未登出服務網站。",
  ],
  返回: ["Back", "返回"],
  替换连接配置: ["Replace connection configuration", "取代連線設定"],
  "MCP 服务": ["MCP servers", "MCP 服務"],
  "保留同一服务名称，更换传输地址或启动配置。": [
    "Keep the server name; replace its address or launch configuration.",
    "保留同一服務名稱，更換傳輸位址或啟動設定。",
  ],
  "管理此服务的连接配置与可用工具。": [
    "Manage this service's connection and available tools.",
    "管理此服務的連線設定與可用工具。",
  ],
  "连接外部工具和数据源，扩展 Clew 能力。": [
    "Connect external tools and data sources to extend Clew.",
    "連接外部工具和資料來源，擴充 Clew 能力。",
  ],
  "当前会话 MCP 工具": ["Current conversation MCP tools", "目前對話 MCP 工具"],
  "当前会话尚未发布 MCP 工具。": [
    "No MCP tools published for this conversation yet.",
    "目前對話尚未發布 MCP 工具。",
  ],
  已登记的服务: ["Registered servers", "已登記的服務"],
  "正在读取本机配置…": ["Reading local configuration…", "正在讀取本機設定…"],
  "未能载入服务列表。": ["Could not load servers.", "未能載入服務清單。"],
  "还没有添加 MCP 服务。": [
    "No MCP servers added yet.",
    "還沒有新增 MCP 服務。",
  ],
  本页尚未检查: ["Not checked on this page", "本頁尚未檢查"],
  已启用: ["Enabled", "已啟用"],
  已停用: ["Disabled", "已停用"],
  " 项工具": [" tools", " 項工具"],
  未选择工具: ["No tools selected", "未選擇工具"],
  "已允许资源，但服务未声明": [
    "Resources allowed, but not declared by server",
    "已允許資源，但服務未宣告",
  ],
  "已允许资源，启用前请检查": [
    "Resources allowed; check before enabling",
    "已允許資源，啟用前請檢查",
  ],
  已允许资源: ["Resources allowed", "已允許資源"],
  "配置 ": ["Configure ", "設定 "],
  服务详情: ["Server details", "服務詳細資料"],
  "启用 ": ["Enable ", "啟用 "],
  "ChatGPT 账号": ["ChatGPT account", "ChatGPT 帳號"],
  查找技能: ["Find skills", "尋找技能"],
  "草稿已变化，请重新打开技能目录后再插入。": [
    "The draft changed. Reopen the skill catalog before inserting.",
    "草稿已變化，請重新開啟技能目錄後再插入。",
  ],
  技能: ["Skills", "技能"],
  部分技能无法读取: ["Some skills could not be read", "部分技能無法讀取"],
  " 条诊断）": [" diagnostics)", " 條診斷）"],
  "没有匹配的技能。": ["No matching skills.", "沒有符合的技能。"],
  "没有发现已配置的技能。": [
    "No configured skills found.",
    "沒有發現已設定的技能。",
  ],
  已禁用: ["Disabled", "已停用"],
  允许自动使用: ["Automatic use allowed", "允許自動使用"],
  仅显式调用: ["Explicit use only", "僅明確呼叫"],
  禁用: ["Disable", "停用"],
  启用: ["Enable", "啟用"],
  "插入 $": ["Insert $", "插入 $"],
  插入: ["Insert", "插入"],
  "保存中…": ["Saving…", "儲存中…"],
  "受保护输入暂不可用，请重新打开表单": [
    "Protected input is unavailable. Reopen the form.",
    "受保護輸入暫不可用，請重新開啟表單",
  ],
  "已创建的自定义接入不能改名。": [
    "The name of an existing Custom connection cannot be changed.",
    "已建立的自訂連線不能更名。",
  ],
  "已有同名接入，保存不会覆盖它。": [
    "This name is already in use. Saving won't replace the other connection.",
    "已有同名連線，儲存不會覆蓋它。",
  ],
  "服务已接入。": ["Service connected.", "服務已連接。"],
  "Clew 接入已断开。共享授权未改动。": [
    "Clew connection removed. Shared authorization was not changed.",
    "Clew 連線已中斷。共用授權未變更。",
  ],
  "服务已断开，关联模型已移除。": [
    "Service disconnected and its models removed.",
    "服務已中斷，關聯模型已移除。",
  ],
  "模型 ID（可选）": ["Model ID (optional)", "模型 ID（選用）"],
  查询模型: ["Query models", "查詢模型"],
  查询结果: ["Catalog results", "查詢結果"],
  已添加: ["Added", "已新增"],
  "准备输入…": ["Preparing input…", "準備輸入…"],
  扩展与插件: ["Extensions and plugins", "擴充與外掛"],
  "管理本机插件、技能和 MCP 服务。": [
    "Manage local plugins, skills, and MCP servers.",
    "管理本機外掛、技能和 MCP 服務。",
  ],
  插件: ["Plugins", "外掛"],
  内置目录: ["Built-in catalog", "內建目錄"],
  筛选插件: ["Filter plugins", "篩選外掛"],
  搜索插件: ["Search plugins", "搜尋外掛"],
  "搜索插件名称或能力…": [
    "Search plugins by name or capability…",
    "搜尋外掛名稱或能力…",
  ],
  已安装: ["Installed", "已安裝"],
  未安装: ["Not installed", "未安裝"],
  "无需 API Key": ["No API key required", "無需 API Key"],
  安装: ["Install", "安裝"],
  返回扩展与插件: ["Back to extensions and plugins", "返回擴充與外掛"],
  安装并启用: ["Install and enable", "安裝並啟用"],
  卸载插件: ["Uninstall plugin", "解除安裝外掛"],
  确认卸载插件: ["Confirm plugin uninstall", "確認解除安裝外掛"],
  确认卸载: ["Confirm uninstall", "確認解除安裝"],
  包含能力: ["Included capabilities", "包含的能力"],
  连接有问题: ["Connection problem", "連線有問題"],
  尚未测试: ["Not tested", "尚未測試"],
  已加载: ["Loaded", "已載入"],
  加载失败: ["Could not load", "載入失敗"],
  "API Key（可选）": ["API key (optional)", "API Key（選用）"],
  "已保存 API Key": ["API key saved", "已儲存 API Key"],
  使用匿名连接: ["Anonymous connection", "使用匿名連線"],
  "无需 API Key 即可使用。可在安装后添加 Key 以提高限额。": [
    "No API key is required. Add a key after installation for higher limits.",
    "無需 API Key 即可使用。可在安裝後新增 Key 以提高限額。",
  ],
  "更换 API Key": ["Replace API key", "更換 API Key"],
  "添加 API Key": ["Add API key", "新增 API Key"],
  "保存 API Key": ["Save API key", "儲存 API Key"],
  "移除 Key": ["Remove key", "移除 Key"],
  测试连接: ["Test connection", "測試連線"],
  停用插件: ["Disable plugin", "停用外掛"],
  启用插件: ["Enable plugin", "啟用外掛"],
  "正在读取插件目录…": ["Loading plugin catalog…", "正在讀取外掛目錄…"],
  "无法读取插件目录。": [
    "Could not load the plugin catalog.",
    "無法讀取外掛目錄。",
  ],
  "没有匹配的插件。": ["No matching plugins.", "找不到符合的外掛。"],
  "打开一个项目后可以查看该项目的技能目录。": [
    "Open a project to see its skill catalog.",
    "開啟專案後可以檢視它的技能目錄。",
  ],
  管理插件: ["Manage plugin", "管理外掛"],
  "同名的手动 MCP 服务仍在使用。没有修改该服务。": [
    "A manually configured MCP server uses this name. It was not changed.",
    "已有同名的手動 MCP 服務。該服務未變更。",
  ],
  "连接测试通过。": ["Connection test passed.", "連線測試通過。"],
  "连接测试未通过。可重试或检查网络与 API Key。": [
    "Connection test failed. Retry or check the network and API key.",
    "連線測試未通過。可重試或檢查網路與 API Key。",
  ],
  "插件已安装并启用。": ["Plugin installed and enabled.", "外掛已安裝並啟用。"],
  "插件已启用。": ["Plugin enabled.", "外掛已啟用。"],
  "插件已停用。保存的凭证已保留。": [
    "Plugin disabled. Saved credentials were kept.",
    "外掛已停用。已儲存的憑證仍保留。",
  ],
  "插件已卸载。": ["Plugin uninstalled.", "外掛已解除安裝。"],
  "API Key 已保存。": ["API key saved.", "API Key 已儲存。"],
  "已移除 API Key，将使用匿名连接。": [
    "API key removed. Connections will use anonymous access.",
    "已移除 API Key，將使用匿名連線。",
  ],
  "正在处理…": ["Working…", "正在處理…"],
  不可用: ["Unavailable", "無法使用"],
  连接失败: ["Connection failed", "連線失敗"],
  全部: ["All", "全部"],
  配置: ["Configure", "設定"],
  清理未完成: ["Cleanup incomplete", "清理未完成"],
  "清理未完成，可重新执行卸载。": [
    "Cleanup did not finish. Run uninstall again to complete it.",
    "清理未完成，可重新執行解除安裝。",
  ],
  "不填也能连接。添加 API Key 可提高限额。": [
    "A key is optional and can increase rate limits.",
    "不填也能連線。新增 API Key 可提高限額。",
  ],
  "API Key 可选": ["Optional API key", "API Key 選用"],
  "OAuth 授权": ["OAuth authorization", "OAuth 授權"],
  待配置: ["Setup required", "待設定"],
  授权已失效: ["Authorization expired", "授權已失效"],
  "授权已失效，请重新授权。": [
    "Authorization expired. Sign in again.",
    "授權已失效，請重新授權。",
  ],
  本机授权不可用: ["Local authorization unavailable", "本機授權無法使用"],
  尚未检查: ["Not checked", "尚未檢查"],
  "未找到 gh CLI": ["gh CLI not found", "找不到 gh CLI"],
  "gh 尚未登录": ["gh not signed in", "gh 尚未登入"],
  "gh 已登录": ["gh signed in", "gh 已登入"],
  "无法读取 gh 状态": ["Could not read gh status", "無法讀取 gh 狀態"],
  "检查 gh 状态": ["Check gh status", "檢查 gh 狀態"],
  "正在等待浏览器授权…": [
    "Waiting for browser authorization…",
    "正在等待瀏覽器授權…",
  ],
  已授权: ["Authorized", "已授權"],
  "已通过 GitHub App 设备登录（Device Flow）连接，可在此断开。": [
    "Connected via GitHub App Device Flow. Disconnect here.",
    "已透過 GitHub App 裝置登入（Device Flow）連線，可在此中斷。",
  ],
  "通过系统浏览器授权，可在此断开。": [
    "Authorize in your browser. Revoke this connection here.",
    "透過系統瀏覽器授權，可在此中斷連線。",
  ],
  登录并授权: ["Sign in and authorize", "登入並授權"],
  重新连接: ["Reconnect", "重新連線"],
  断开授权: ["Disconnect authorization", "中斷授權"],
  插件选项: ["Plugin options", "外掛選項"],
  安装插件: ["Install plugin", "安裝外掛"],
  "插件选项已保存。": ["Plugin options saved.", "外掛選項已儲存。"],
  "已断开授权。": ["Authorization disconnected.", "已中斷授權。"],
  "已完成授权。": ["Authorization complete.", "已完成授權。"],
  "未能完成授权，请重试。": [
    "Could not complete authorization. Try again.",
    "未能完成授權，請重試。",
  ],
  "未能取消授权。": ["Could not cancel authorization.", "未能取消授權。"],
  使用只读权限: ["Read-only access", "使用唯讀權限"],
  工具集: ["Toolsets", "工具集"],
  更换: ["Replace", "更換"],
  修复插件包: ["Repair plugin package", "修復外掛程式套件"],
  "插件包已修复。": ["Plugin package repaired.", "外掛程式套件已修復。"],
  "旧资源已清理。": ["Old resources removed.", "舊資源已清理。"],
  "旧资源清理未完成，请重试清理。": [
    "Some old resources remain. Retry cleanup.",
    "舊資源清理未完成，請重試清理。",
  ],
  "插件已更新，旧资源待清理。": [
    "Plugin updated. Old resources need cleanup.",
    "外掛程式已更新，舊資源待清理。",
  ],
  "本机插件包缺失或校验失败。请从原来源恢复这个版本。": [
    "The local package is missing or invalid. Restore this version from its original source.",
    "本機外掛程式套件缺失或驗證失敗。請從原來源還原此版本。",
  ],
  重试清理: ["Retry cleanup", "重試清理"],
  恢复前版: ["Restore previous version", "還原前版"],
  确认恢复前版: ["Confirm restore", "確認還原前版"],
  "保留当前启停状态。旧凭证和权限不会恢复，启动命令和工具需要重新批准。": [
    "The enabled state stays the same. Old credentials and permissions are not restored. Approve launch commands and tools again.",
    "保留目前啟停狀態。舊憑證和權限不會還原，啟動命令和工具需要重新核准。",
  ],
  "已恢复前版。请检查服务授权和工具权限。": [
    "Previous version restored. Check service authorization and tool permissions.",
    "已還原前版。請檢查服務授權和工具權限。",
  ],
  "当前平台不支持 OAuth 登录": [
    "OAuth sign-in is not supported on this platform",
    "目前平台不支援 OAuth 登入",
  ],
  "本机 CLI": ["Local CLI", "本機 CLI"],
  本机命令行: ["Local command line", "本機命令列"],
  连接向导: ["Connection setup", "連線精靈"],
  "安装本机 CLI": ["Install the local CLI", "安裝本機 CLI"],
  "按系统选择 Google 官方原生安装方式：": [
    "Choose Google's native installation method for your OS:",
    "依作業系統選擇 Google 官方原生安裝方式：",
  ],
  查看官方安装指南: ["Official installation guide", "查看官方安裝指南"],
  完成本机授权: ["Authorize access locally", "完成本機授權"],
  "使用自己的 Google Cloud 项目和账号，为所选服务完成本机授权。CLI 可能申请比 Clew 默认启用更广的权限。":
    [
      "Use your Google Cloud project and account to authorize the selected services locally. The CLI may request broader permissions than Clew enables by default.",
      "使用自己的 Google Cloud 專案與帳戶，為所選服務完成本機授權。CLI 可能申請比 Clew 預設啟用更廣的權限。",
    ],
  查看个人项目设置指南: [
    "Personal project setup guide",
    "查看個人專案設定指南",
  ],
  复制授权命令: ["Copy sign-in command", "複製授權命令"],
  检测并连接: ["Check and connect", "檢查並連線"],
  尚未检测: ["Not checked", "尚未檢查"],
  待检测: ["Awaiting check", "待檢查"],
  未连接: ["Not connected", "未連線"],
  "未找到 CLI": ["CLI not found", "找不到 CLI"],
  待授权: ["Authorization needed", "待授權"],
  读取权限不足: ["Missing read permissions", "讀取權限不足"],
  本机检查通过: ["Local check passed", "本機檢查通過"],
  待确认: ["Pending check", "待確認"],
  检测未通过: ["Check failed", "檢查未通過"],
  "检测中…": ["Checking…", "檢查中…"],
  重新检测: ["Check again", "重新檢查"],
  "安装插件后，可在这里检测。": [
    "Install the plugin to run a check here.",
    "安裝外掛後，可在此檢查。",
  ],
  "启用插件后，可在这里检测。": [
    "Enable the plugin to run a check here.",
    "啟用外掛後，可在此檢查。",
  ],
  "先完成第一步，再回来检测。": [
    "Complete step 1, then check again.",
    "先完成第一步，再回來檢查。",
  ],
  "完成第二步的本机授权后，再回来检测。": [
    "Complete the local authorization in step 2, then check again.",
    "完成第二步的本機授權後，再回來檢查。",
  ],
  "本机写入权限不足，读取仍可用。请在终端运行第 2 步的授权命令，再重新检测。": [
    "Reading still works, but the local authorization lacks write permissions. Run the sign-in command in step 2, then check again.",
    "本機寫入權限不足，讀取仍可用。請在終端機執行第 2 步的授權命令，再重新檢查。",
  ],
  "先启用对应服务。": [
    "Enable the corresponding service first.",
    "請先啟用對應服務。",
  ],
  服务未启用: ["Service disabled", "服務未啟用"],
  写入已就绪: ["Ready to write", "寫入已就緒"],
  写入待检测: ["Write access pending check", "寫入待檢查"],
  写入权限不足: ["Missing write permissions", "寫入權限不足"],
  已就绪: ["Ready", "已就緒"],
  "无法打开文档。": ["Could not open the guide.", "無法開啟指南。"],
  复制文档地址: ["Copy guide link", "複製指南連結"],
  本机授权已变化: ["Local authorization changed", "本機授權已變更"],
  "至少保留一项服务。": [
    "Keep at least one service enabled.",
    "至少保留一項服務。",
  ],
  "尚未完成本机设置，配套技能仍可使用。": [
    "Local setup is incomplete. The companion skill is still available.",
    "尚未完成本機設定，但配套技能仍可使用。",
  ],
};
export function settingsText(key: string) {
  const value = settingsCatalog[key];
  return value ? translate(key, value[0], value[1]) : key;
}
