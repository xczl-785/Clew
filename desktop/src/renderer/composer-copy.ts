// Authored composer copy, separate from user/model text and protocol IDs.
import { tr, translate } from "./i18n";

const copy: Record<string, readonly [string, string]> = {
  "找不到或无法读取标准 Google ADC。请先配置应用默认凭据；仅登录 gcloud 账号不等于设置 ADC。":
    [
      "Standard Google ADC could not be found or read. Set up Application Default Credentials first; signing in to gcloud alone does not set up ADC.",
      "找不到或無法讀取標準 Google ADC。請先設定應用程式預設憑據；只登入 gcloud 帳號不等於設定 ADC。",
    ],
  "标准 Google ADC 的格式或必需信息无效。请修复或重建标准 ADC 后再发送。": [
    "Standard Google ADC has an invalid format or missing required information. Repair or recreate ADC before sending again.",
    "標準 Google ADC 的格式或必要資訊無效。請修復或重建標準 ADC 後再傳送。",
  ],
  "当前 ADC 凭据类型不受支持。请按 Google 指南配置支持的标准 ADC。": [
    "This ADC credential type is not supported. Set up a supported standard ADC source using Google’s guide.",
    "目前的 ADC 憑據類型不受支援。請依 Google 指南設定受支援的標準 ADC。",
  ],
  "无法用标准 Google ADC 获取访问令牌。请检查 ADC 授权或重新配置标准 ADC。": [
    "Could not get an access token using standard Google ADC. Check or renew standard ADC authorization.",
    "無法以標準 Google ADC 取得存取權杖。請檢查 ADC 授權或重新設定標準 ADC。",
  ],
  "暂时无法取得 Google ADC 令牌。请检查网络，稍后再发送；这不等于凭据失效。": [
    "A Google ADC token was temporarily unavailable. Check the network and try later; this does not mean the credentials are invalid.",
    "暫時無法取得 Google ADC 權杖。請檢查網路，稍後再傳送；這不等於憑據失效。",
  ],
  "未能准备 Vertex AI 请求凭据，本次生成请求未发送。": [
    "Could not prepare Vertex AI request credentials. The generation request was not sent.",
    "未能準備 Vertex AI 請求憑據，本次生成請求未傳送。",
  ],
  "未能取得本轮认证状态。请检查本轮已有结果后再继续。": [
    "Authentication state for this turn was unavailable. Check this turn’s existing results before continuing.",
    "未能取得本輪認證狀態。請檢查本輪既有結果後再繼續。",
  ],

  "Google 未接受当前凭据。请检查此接入的密钥或标准 ADC，再重新发送。": [
    "Google did not accept these credentials. Check this connection’s key or standard ADC before sending again.",
    "Google 未接受目前憑據。請檢查此接入的金鑰或標準 ADC，再重新傳送。",
  ],
  "Google 拒绝访问此资源。请检查此接入的项目与 IAM 权限。": [
    "Google denied resource access. Check this connection’s project and IAM permissions.",
    "Google 拒絕存取此資源。請檢查此接入的專案與 IAM 權限。",
  ],
  "当前 Google 项目尚未启用所需 API。请核对此接入的项目配置。": [
    "The required API is not enabled in this Google project. Check this connection’s project.",
    "目前 Google 專案尚未啟用所需 API。請核對此接入的專案設定。",
  ],
  "Google 项目或计费资格不满足此次请求。请核对该项目，不必盲目更换密钥。": [
    "The Google project or billing eligibility does not meet this request. Check the project; changing keys may not help.",
    "Google 專案或計費資格不符合此次請求。請核對該專案，不必盲目更換金鑰。",
  ],
  "Google 未找到所选模型或位置。请核对此接入的模型 ID 与位置。": [
    "Google could not find the selected model or location. Check this connection’s model ID and location.",
    "Google 未找到所選模型或位置。請核對此接入的模型 ID 與位置。",
  ],
  "Google 暂时限制了请求或可用资源。请稍后重试；这不等同于凭据失效。": [
    "Google temporarily limited requests or available resources. Try later; this does not mean the credential is invalid.",
    "Google 暫時限制了請求或可用資源。請稍後重試；這不等同於憑據失效。",
  ],
  "Google 未接受请求格式。可能涉及协议或签名续接；请保留错误信息，不必更换凭据。":
    [
      "Google did not accept the request format. This may involve protocol or signature replay; retain this error rather than replacing credentials.",
      "Google 未接受請求格式。可能涉及協定或簽章續接；請保留錯誤資訊，不必更換憑據。",
    ],
  "Google 未提供可接受的回复，本轮未完成。请检查输入；未将空回复视为成功。": [
    "Google did not provide an acceptable response. The turn is incomplete; check the input. An empty reply was not treated as success.",
    "Google 未提供可接受的回覆，本輪未完成。請檢查輸入；未將空回覆視為成功。",
  ],
  "Google 回复未完整结束，本轮未完成。已有工具结果保留，不会自动重做。": [
    "The Google response did not finish completely. Existing tool results are preserved and will not be replayed automatically.",
    "Google 回覆未完整結束，本輪未完成。既有工具結果保留，不會自動重做。",
  ],
  检查此模型的接入: ["Review this model’s connection", "檢查此模型的接入"],
  等待审批: ["Awaiting approval", "等待審批"],
  正在收尾: ["Finishing", "正在收尾"],
  正在压缩上下文: ["Compacting context", "正在壓縮上下文"],
  "再次发送前，先核对本轮已产生的改动。": [
    "Check the changes made during this turn before sending again.",
    "再次傳送前，請先核對本輪已產生的變更。",
  ],
  将本轮技能指示放回草稿: [
    "Return this turn's Skill instruction to the draft",
    "將本輪技能指示放回草稿",
  ],
  将本轮首条输入放回草稿: [
    "Return this turn's first input to the draft",
    "將本輪首則輸入放回草稿",
  ],
  "ChatGPT 共享用量已达上限。": [
    "ChatGPT shared usage is at its limit.",
    "ChatGPT 共用用量已達上限。",
  ],
  "当前模型配置或凭据不可用。本次未发送到模型服务，请核对模型和接入。": [
    "The current model configuration or credentials are unavailable. This request was not sent to the model service. Check the model and connection.",
    "目前模型設定或憑證無法使用。本次未傳送至模型服務，請核對模型和接入。",
  ],
  "模型服务未接受当前认证。请检查模型接入。": [
    "The model service did not accept the credentials. Check the connection settings.",
    "模型服務未接受目前的認證，請檢查模型接入。",
  ],
  "模型服务限制了本次请求。请稍后再试。": [
    "The model service rate-limited this request. Try again later.",
    "模型服務限制了這次請求，請稍後再試。",
  ],
  "模型服务未接受当前思考等级。请检查配置。": [
    "The model service rejected the selected reasoning level. Check the settings.",
    "模型服務未接受目前的思考等級，請檢查設定。",
  ],
  "当前模型不支持这些图片，本次未发送到模型服务；图片仍保留在草稿。": [
    "The current model cannot accept these images. Nothing was sent to the model service; the images remain in the draft.",
    "目前模型不支援這些圖片，本次未傳送至模型服務；圖片仍保留在草稿。",
  ],
  "模型服务拒绝了本次请求。请检查模型配置或调整输入。": [
    "The model service rejected this request. Check the model settings or adjust the input.",
    "模型服務拒絕了這次請求，請檢查模型設定或調整輸入。",
  ],
  "模型服务拒绝了过大的请求。可减少图片、压缩后再附，或缩短输入后重试。": [
    "The model service rejected an oversized request. Use fewer images, reduce their size and attach again, or shorten the input before retrying.",
    "模型服務拒絕了過大的請求。可減少圖片、壓縮後再附，或縮短輸入後重試。",
  ],
  "本次未能连接模型服务或等待超时。请检查连接。": [
    "The model service could not be reached or timed out. Check the connection.",
    "這次無法連線至模型服務或等待逾時，請檢查連線。",
  ],
  "模型没有返回正文或工具调用。请检查服务是否支持当前协议。": [
    "The model returned neither text nor a tool call. Check that the service supports the selected protocol.",
    "模型沒有傳回正文或工具呼叫。請檢查服務是否支援目前的協定。",
  ],
  "响应流结束时缺少完成事件。请检查网络或代理是否中断了传输。": [
    "The response stream ended without a completion event. Check for a network or proxy interruption.",
    "回應串流結束時缺少完成事件。請檢查網路或代理是否中斷了傳輸。",
  ],
  "模型返回的工具调用缺少完整的标识或名称。请检查模型的工具调用支持。": [
    "A model tool call had an incomplete ID or name. Check the model’s tool calling support.",
    "模型傳回的工具呼叫缺少完整的識別碼或名稱。請檢查模型的工具呼叫支援。",
  ],
  "模型返回的工具参数格式无效。请检查模型的工具调用支持。": [
    "The model returned malformed tool arguments. Check the model’s tool calling support.",
    "模型傳回的工具參數格式無效。請檢查模型的工具呼叫支援。",
  ],
  "模型在同一批调用中重复使用了工具调用 ID。请检查服务的工具调用兼容性。": [
    "The model repeated a tool call ID in one batch. Check the service’s tool calling compatibility.",
    "模型在同一批呼叫中重複使用了工具呼叫 ID。請檢查服務的工具呼叫相容性。",
  ],
  "无法按当前协议解析模型响应。请核对接入协议，使用 clew logs 查找诊断日志。": [
    "Could not parse the model response using the selected protocol. Check the protocol and use clew logs to locate diagnostics.",
    "無法依目前協定解析模型回應。請核對接入協定，使用 clew logs 尋找診斷記錄。",
  ],
  "会话历史无法转换为当前模型的请求格式。请切回原模型或新建会话。": [
    "Conversation history could not be converted to this model’s request format. Switch back to the previous model or start a new conversation.",
    "對話歷史無法轉換為目前模型的請求格式。請切回原模型或開啟新對話。",
  ],
  "模型服务在响应流中报告了限流。请稍后再试。": [
    "The model service reported a rate limit during streaming. Try again later.",
    "模型服務在回應串流中回報了限流。請稍後再試。",
  ],
  "模型服务报告可用额度已耗尽。请检查账号配额或账单。": [
    "The model service reported exhausted quota. Check your quota or billing.",
    "模型服務回報可用額度已耗盡。請檢查帳號配額或帳單。",
  ],
  "模型服务在响应流中报告错误，具体原因尚未识别。请使用 clew logs 查找诊断日志。":
    [
      "The model service reported an unclassified error during streaming. Use clew logs to locate diagnostics.",
      "模型服務在回應串流中回報錯誤，具體原因尚未識別。請使用 clew logs 尋找診斷記錄。",
    ],
  "模型响应无效，具体原因未明。请使用 clew logs 查找日志，核对本轮的 model_attempt_failure 记录。":
    [
      "The model response was invalid for an unknown reason. Use clew logs to locate the model_attempt_failure entry for this turn.",
      "模型回應無效，具體原因未明。請使用 clew logs 尋找記錄，核對本輪的 model_attempt_failure 記錄。",
    ],
  "本轮未能使用会话记录。请重新打开会话确认状态。": [
    "This turn could not use the conversation history. Reopen the conversation to check its state.",
    "本輪無法使用對話記錄，請重新開啟對話確認狀態。",
  ],
  "本轮未能加载技能。请检查此项目的技能配置。": [
    "Could not load Skills for this turn. Check this project's Skill settings.",
    "本輪無法載入技能，請檢查此專案的技能設定。",
  ],
  "本轮超过可用上下文。请缩短输入，或新建对话后继续。": [
    "This turn exceeded available context. Shorten the input or start a new conversation.",
    "本輪超過可用上下文，請縮短輸入或開啟新對話後繼續。",
  ],
  "本轮未能整理上下文。请检查模型配置，或新建对话后继续。": [
    "Could not compact context for this turn. Check model settings or start a new conversation.",
    "本輪無法整理上下文，請檢查模型設定或開啟新對話後繼續。",
  ],
  "本次记录未能保存。请检查磁盘是否可写，再重新打开会话。": [
    "Could not save this record. Check whether the disk is writable and reopen the conversation.",
    "無法儲存這筆記錄，請檢查磁碟是否可寫入後重新開啟對話。",
  ],
  "本轮未完成，未收到具体原因。": [
    "The turn did not complete. No specific reason was reported.",
    "本輪未完成，沒有回報具體原因。",
  ],
  "共享配置已由其他客户端更新。已保留草稿；请核对最新值后重试。": [
    "Another client updated the shared settings. Your draft is safe. Review the latest settings and retry.",
    "其他用戶端已更新共用設定。草稿已保留，請核對最新設定後重試。",
  ],
  "该模型的可选等级已变化。请核对最新配置。": [
    "This model's available levels changed. Check the latest settings.",
    "這個模型的可選等級已變更，請核對最新設定。",
  ],
  "共享配置正在保存，稍后可以重试。": [
    "Shared settings are being saved. Try again shortly.",
    "正在儲存共用設定，稍後可重試。",
  ],
  "暂时无法读取本机配置。你仍可保留草稿或重试。": [
    "Local settings could not be read. Keep your draft or retry.",
    "暫時無法讀取本機設定；你可以保留草稿或重試。",
  ],
  "未能保存共享配置；没有更改本对话。": [
    "Could not save shared settings. This conversation is unchanged.",
    "無法儲存共用設定；未變更此對話。",
  ],
  服务默认: ["Service default", "服務預設"],
  "服务默认（未指定档位）": [
    "Service default (no level specified)",
    "服務預設（未指定等級）",
  ],
  "开启（未指定档位）": ["On (no level specified)", "開啟（未指定等級）"],
  模型: ["Model", "模型"],
  会话权限: ["Conversation permissions", "對話權限"],
  新会话权限: ["New conversation permissions", "新對話權限"],
  "请先处理当前审批请求。": [
    "Resolve the current approval request first.",
    "請先處理目前的審批請求。",
  ],
  "当前模型没有可用的自动审核器。": [
    "Automatic review is unavailable for this model.",
    "此模型沒有可用的自動審核器。",
  ],
  "会话权限已变化。请核对当前权限后重试。": [
    "Conversation permissions changed. Check them and retry.",
    "對話權限已變更，請核對目前權限後重試。",
  ],
  "未能更改会话权限。": [
    "Could not change conversation permissions.",
    "無法變更對話權限。",
  ],
  "模型配置已变化，请重选。": [
    "Model settings changed. Choose again.",
    "模型設定已變更，請重新選擇。",
  ],
  "请等本轮结束再切换。": [
    "Wait for this turn to finish before switching.",
    "請等本輪結束再切換。",
  ],
  "其他客户端正在使用此会话，无法切换。": [
    "Another client is using this conversation. Switching is unavailable.",
    "其他用戶端正在使用此對話，無法切換。",
  ],
  "当前对话无法使用所选模型，已保留原模型。": [
    "This conversation could not use the selected model. The previous model is unchanged.",
    "此對話無法使用所選模型，已保留原模型。",
  ],
  "未能恢复原连接。记录仍在，可尝试重新选择。": [
    "Could not reconnect. The conversation is intact. Try selecting again.",
    "無法恢復原連線，記錄仍在，可嘗試重新選擇。",
  ],
  "未能切换。草稿和对话记录仍在。": [
    "Could not switch. Your draft and conversation are intact.",
    "無法切換，草稿和對話記錄仍在。",
  ],
  选择模型: ["Choose a model", "選擇模型"],
  "未能引用该文件，请确认它位于当前项目内。": [
    "Could not reference that file. Check that it is inside the current project.",
    "無法引用該檔案，請確認它在目前專案內。",
  ],
  "正在更改权限…": ["Changing permissions…", "正在變更權限…"],
  "正在保存共享配置…": ["Saving shared settings…", "正在儲存共用設定…"],
  "Shift + Enter 换行": ["Shift + Enter for a new line", "Shift + Enter 換行"],
  添加到消息: ["Add to message", "加入訊息"],
  选择本地项目: ["Choose a local project", "選擇本機專案"],
  权限: ["Permissions", "權限"],
  模型配置: ["Model selection", "模型選擇"],
  思考等级: ["Reasoning level", "思考等級"],
  选择思考等级: ["Choose a reasoning level", "選擇思考等級"],
  思考: ["Reasoning", "思考"],
  本地项目: ["Local projects", "本機專案"],
  引用项目文件: ["Reference project files", "引用專案檔案"],
  "在光标处插入路径，不上传文件": [
    "Insert a path at the cursor without uploading a file",
    "在游標處插入路徑，不上傳檔案",
  ],
  查看技能: ["View Skills", "查看技能"],
  查看当前项目可用的技能: [
    "View Skills available for this project",
    "查看目前專案可用的技能",
  ],
  "选择已有目录或工作树。当前草稿留在原项目。": [
    "Choose an existing folder or worktree. The draft stays in its original project.",
    "選擇既有資料夾或工作樹。草稿會留在原專案。",
  ],
  "打开文件夹…": ["Open folder…", "開啟資料夾…"],
  "此模型没有已声明的可调等级。": [
    "This model does not report adjustable reasoning levels.",
    "此模型未提供可調整的思考等級。",
  ],
  "请先选择工作模型。": ["Choose a working model first.", "請先選擇工作模型。"],
  "暂时无法读取会话权限。": [
    "Cannot read conversation permissions right now.",
    "暫時無法讀取對話權限。",
  ],
  "正在读取权限…": ["Loading permissions…", "正在讀取權限…"],
  需要时询问: ["Ask when needed", "需要時詢問"],
  "普通命令受限免审，需要审批时询问你。": [
    "Ordinary commands run in the sandbox without approval; ask when needed.",
    "普通命令受限免審，需要審批時詢問你。",
  ],
  "审批请求由模型审核，显式 prompt 仍需人工确认。": [
    "A model reviews approval requests; explicit prompt rules still require human confirmation.",
    "審批請求由模型審核，顯式 prompt 仍需人工確認。",
  ],
  "关闭命令沙箱；显式 forbidden、prompt 仍拒绝。": [
    "Disables command sandboxing; explicit forbidden and prompt rules still block commands.",
    "關閉命令沙箱；顯式 forbidden、prompt 仍拒絕。",
  ],
  缺少所需的环境凭据: [
    "Required environment credentials are missing",
    "缺少必要的環境憑證",
  ],
  桌面未能确认凭据: [
    "Desktop could not verify credentials",
    "桌面無法確認憑證",
  ],
  自定义服务: ["Custom service", "自訂服務"],
  其他服务: ["Other services", "其他服務"],
  搜索模型: ["Search models", "搜尋模型"],
  "搜索模型或服务…": ["Search models or services…", "搜尋模型或服務…"],
  "选择工作模型 · 已在运行的轮不受影响": [
    "Choose a working model. A running turn will not change.",
    "選擇工作模型。不影響正在執行的回合。",
  ],
  原选项: ["Previous selection:", "原選項："],
  "已无法选择；可改选其他模型。": [
    "is no longer available. Choose another model.",
    "已無法選擇，可改選其他模型。",
  ],
  "没有匹配的可选模型。": [
    "No available models match.",
    "沒有符合的可用模型。",
  ],
  凭据待确认的模型: ["Models with unverified credentials", "憑證待確認的模型"],
  "未找到可选模型。可在下方「管理模型与接入」里添加。": [
    "No available models. Use Manage models and providers to add one.",
    "找不到可用模型。可從下方「管理模型與接入」新增。",
  ],
  "正在读取技能…": ["Loading Skills…", "正在讀取技能…"],
  "无法读取技能。": ["Could not load Skills.", "無法讀取技能。"],
  "部分技能无法读取。": [
    "Some Skills could not be loaded.",
    "部分技能無法讀取。",
  ],
  "没有匹配的可用技能。": [
    "No available Skills match.",
    "沒有符合的可用技能。",
  ],
  技能: ["Skills", "技能"],
  技能候选: ["Skill suggestions", "技能建議"],
  "从哪里开始？": ["Where to begin?", "從哪裡開始？"],
  "先配置一个模型，再发送你的第一条消息。": [
    "Set up a model before sending your first message.",
    "先設定模型，再傳送第一則訊息。",
  ],
  "当前模型缺少所需凭据。你也可以在输入框切换模型。": [
    "The current model lacks required credentials. You can switch models in the composer.",
    "目前模型缺少必要憑證。你也可以在輸入框中切換模型。",
  ],
  配置模型: ["Set up a model", "設定模型"],
  打开一个项目: ["Open a project", "開啟專案"],
  "选择本地文件夹作为工作目录，再开始对话。": [
    "Choose a local folder as the workspace, then start a conversation.",
    "選擇本機資料夾作為工作目錄，再開始對話。",
  ],
  "正在选择…": ["Selecting…", "正在選擇…"],
  已保存的会话: ["Saved conversation", "已儲存的對話"],
  工作台: ["Workbench", "工作台"],
  消息: ["Message", "訊息"],
  当前会话仅可阅读: ["This conversation is read-only", "此對話僅供閱讀"],
  "添加待发消息…": ["Queue a message…", "加入待傳送訊息…"],
  "添加本轮指示…": ["Steer the current turn…", "加入本輪指示…"],
  正在准备会话: ["Preparing the conversation", "正在準備對話"],
  "此草稿已达到技能引用上限。": [
    "This draft has reached the Skill reference limit.",
    "此草稿已達技能引用上限。",
  ],
  发送: ["Send", "傳送"],
  停止: ["Stop", "停止"],
  插入指示: ["Steer current turn", "插入本輪指示"],
  本地命令: ["Local commands", "本機命令"],
  "压缩请求仍在处理中。": [
    "Compaction is still being requested.",
    "仍在請求壓縮。",
  ],
  "未发草稿仍在。": ["Your unsent draft is safe.", "尚未傳送的草稿仍在。"],
  执行本地命令: ["Run local command", "執行本機命令"],
  "当前任务仍在运行；请等待结束。压缩可按队列模式排队。": [
    "A task is running. Wait for it to finish, or queue compaction in queue mode.",
    "目前仍在執行任務，請等待結束；可用佇列模式安排壓縮。",
  ],
  "尚有未确认输入；请核对历史，取回不会自动发送。": [
    "Some inputs are unconfirmed. Check the transcript; retrieving does not send them.",
    "仍有未確認的輸入，請核對記錄；取回不會自動傳送。",
  ],
  取回未确认输入: ["Retrieve unconfirmed input", "取回未確認的輸入"],
  "上次未收到记录回执的输入已放回草稿。请先核对历史；不会自动重发。": [
    "Input without a record receipt was returned to the draft. Check the transcript. It will not resend automatically.",
    "上次未收到記錄回執的輸入已放回草稿。請核對記錄，不會自動重傳。",
  ],
  "当前还没有可压缩的会话。": [
    "There is no conversation to compact yet.",
    "目前沒有可壓縮的對話。",
  ],
  "无法取得当前会话的写入权。": [
    "Could not obtain write access to this conversation.",
    "無法取得此對話的寫入權。",
  ],
  "此会话有过多尚未确认的输入，请等待回执。": [
    "Too many inputs are unconfirmed. Wait for their record receipts.",
    "有太多輸入尚未確認，請等候記錄回執。",
  ],
  "此会话已有 32 条待发消息。": [
    "This conversation already has 32 queued messages.",
    "此對話已有 32 則待傳送訊息。",
  ],
  当前没有可压缩的内容: [
    "There is no content to compact",
    "目前沒有可壓縮的內容",
  ],
  上下文已压缩: ["Context compacted", "上下文已壓縮"],
  会话列表: ["Conversation list", "對話清單"],
  语言设置: ["Language settings", "語言設定"],
  用量: ["Usage", "用量"],
  压缩当前会话: ["Compact the current conversation", "壓縮目前對話"],
  待发消息: ["Queued messages", "待傳送訊息"],
  待发: ["Queued", "待傳送"],
  发送下一条: ["Send the next message", "傳送下一則訊息"],
  连接已断开: ["Disconnected", "連線已中斷"],
  未能完成操作: ["Could not complete the operation", "無法完成操作"],
  打开用量: ["Open usage", "開啟用量"],
  "未能为这次会话准备可用模型。草稿仍在，请在输入栏选择模型，或核对接入。": [
    "Could not prepare a model. Your draft is safe; choose a model in the composer or check the connection.",
    "無法準備可用模型。草稿已保留，請在輸入欄選擇模型或核對接入。",
  ],
  "未能为这次会话准备可用模型。草稿仍在，请核对模型和接入。": [
    "Could not prepare a model. Your draft is safe; check the model and connection.",
    "無法準備可用模型。草稿已保留，請核對模型和接入。",
  ],
  "所选技能已不可用。草稿仍在，请删除原引用后重新选择。": [
    "The selected Skill is unavailable. Your draft is safe; remove the reference and choose again.",
    "所選技能已無法使用。草稿已保留，請移除原引用後重新選擇。",
  ],
  "暂时无法校验所选技能。草稿仍在，请稍后重试。": [
    "Could not verify the selected Skill right now. Your draft is safe; try again later.",
    "目前無法核對所選技能。草稿已保留，請稍後重試。",
  ],
  "输入文件名或相对路径开始搜索。": [
    "Type a filename or relative path to search.",
    "輸入檔名或相對路徑以搜尋。",
  ],
  "正在查找路径…": ["Searching paths…", "正在尋找路徑…"],
  "正在处理会话，稍后查找。": [
    "The conversation is busy. Search again shortly.",
    "正在處理對話，稍後可再尋找。",
  ],
  "路径查找失败，可改用文件按钮。": [
    "Path search failed. You can use the file button instead.",
    "路徑搜尋失敗，可改用檔案按鈕。",
  ],
  "结果范围受限。": ["Results are limited.", "結果範圍受限。"],
  "当前权限不允许搜索项目路径。": [
    "Current permissions do not allow project path search.",
    "目前權限不允許搜尋專案路徑。",
  ],
  "没有匹配的路径。": ["No matching paths.", "沒有符合的路徑。"],
  项目路径: ["Project paths", "專案路徑"],
  "包含忽略项（F9）": ["Include ignored items (F9)", "包含忽略項目（F9）"],
  包含忽略项: ["Include ignored items", "包含忽略項目"],
  项目路径候选: ["Project path suggestions", "專案路徑建議"],
  不是项目内的可引用路径: [
    "Not a path that can be referenced inside this project",
    "不是此專案內可引用的路徑",
  ],
  默认: ["Default", "預設"],
  极低: ["Minimal", "極低"],
  低: ["Low", "低"],
  中: ["Medium", "中"],
  高: ["High", "高"],
  很高: ["Very high", "很高"],
  最高: ["Maximum", "最高"],
  开启: ["On", "開啟"],
  未报告: ["Not reported", "未回報"],
};

export function composerCopy(key: string): string {
  const value = Object.hasOwn(copy, key) ? copy[key] : undefined;
  return value ? translate(key, value[0], value[1]) : tr(key);
}
