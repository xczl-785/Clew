diagnostics-operation-generation = 模型请求
diagnostics-operation-probe = 连接测试
diagnostics-operation-catalog = 模型目录获取
diagnostics-failed = { $operation }失败：{ $reason }
diagnostics-http = HTTP { $status }；{ $reason }
diagnostics-authorization-http = ChatGPT授权服务请求返回HTTP { $status }；请检查网络代理和访问限制，必要时在 /configure 重新登录
diagnostics-usage-limit = ChatGPT共享额度已达上限；Manage usage：https://chatgpt.com/settings/usage
diagnostics-usage-unavailable = ChatGPT共享额度服务暂时不可用；稍后重试或查看 Manage usage：https://chatgpt.com/settings/usage
diagnostics-service-error = 模型服务返回错误，具体原因尚未识别；请查看诊断日志中的错误码
diagnostics-siwc-auth = ChatGPT账号授权已失效；请在 /configure 重新登录
diagnostics-siwc-permission = ChatGPT账号或共享额度权限不足；在 /configure 管理账号和 Manage usage
diagnostics-siwc-rate = ChatGPT请求频率或共享额度受限；查看 Manage usage：https://chatgpt.com/settings/usage
diagnostics-balance = 账户余额不足；请检查对应服务账户余额
diagnostics-mimo-auth = 认证失败；请在 /configure 核对 API / Token Plan 密钥与端点是否配对
diagnostics-mimo-rate = 请求受限，可能是频率限制或套餐限额；请检查套餐状态与请求频率
diagnostics-moderation = 请求未通过内容审核；请检查本次请求内容
diagnostics-authentication = 认证失败；请在 /configure 核对密钥与接入地址
diagnostics-forbidden = 服务拒绝访问；请检查账户权限、访问策略与接入地址，不能据此确定密钥错误
diagnostics-catalog-missing = 目录地址未找到；请检查接入根地址与目录接口，这不证明生成接口不可用
diagnostics-resource-missing = 请求地址或资源未找到；请在 /configure 检查根地址、接口协议与模型 ID，不能据此确定模型不存在
diagnostics-rate = 请求受限；请检查请求频率和服务限额
diagnostics-rejected = 服务拒绝请求；请检查接口协议、模型 ID 与请求参数
diagnostics-reasoning-effort = 当前模型不接受所选思考参数；请在 /models 选择受支持的思考档位或服务默认
diagnostics-server = 服务暂时不可用；请稍后重试并检查服务状态
diagnostics-status = 服务返回失败状态；请检查接入配置与服务状态
diagnostics-timeout = 网络等待超时；请检查网络和服务响应速度
diagnostics-connection = 连接未建立；请检查网络、代理与接入地址
diagnostics-proxy-config = 代理配置无效；请检查系统代理或环境代理设置
diagnostics-proxy-automatic = 当前不支持自动代理配置；请使用受支持的系统、手动代理或直连设置
diagnostics-proxy-failed = 代理发现或连接失败；请检查代理是否可用后重试
diagnostics-transport-request = 请求传输失败；请检查接入地址与网络配置
diagnostics-transport = 网络传输失败；请检查网络与服务状态
diagnostics-siwc-signin = ChatGPT账号需要登录或开放共享额度；请在 /configure 管理账号
diagnostics-request-rejected = 请求被拒绝；请检查协议、模型 ID 与请求参数
diagnostics-unavailable = 服务或网络不可用；请检查网络与服务状态
diagnostics-empty-response = 模型没有返回正文或工具调用。请检查服务是否支持当前协议
diagnostics-missing-terminal-event = 响应流结束时缺少完成事件。请检查网络或代理是否中断了传输
diagnostics-incomplete-tool-identity = 模型返回的工具调用缺少完整的标识或名称。请检查模型的工具调用支持
diagnostics-malformed-tool-arguments = 模型返回的工具参数格式无效。请检查模型的工具调用支持
diagnostics-duplicate-tool-call-id = 模型在同一批调用中重复使用了工具调用 ID。请检查服务的工具调用兼容性
diagnostics-provider-response-parse = 无法按当前协议解析模型响应。请核对接入协议，使用 clew logs 查找诊断日志
diagnostics-output-limit-reached = 模型输出达到上限，本轮响应已截断。可以输入继续，或调高模型输出上限
diagnostics-context-window-exceeded = 本轮响应达到模型上下文窗口上限。请缩短输入、整理上下文或切换更大容量的模型后继续
diagnostics-model-refusal = 模型明确拒绝了本次响应。请调整请求后继续
diagnostics-provider-paused = 模型服务明确暂停了本轮响应，尚未完成。本次响应未派发工具调用，可以继续
diagnostics-malformed-function-call = 模型服务报告函数调用格式有误。本次响应未派发工具调用，可以重试请求
diagnostics-history-projection-invalid = 会话历史无法转换为当前模型的请求格式。请切回原模型或新建会话
diagnostics-stream-rate-limited = 模型服务在响应流中报告了限流。请稍后再试
diagnostics-quota-exhausted = 模型服务报告可用额度已耗尽。请检查账号配额或账单
diagnostics-images-unsupported = 当前模型不支持这些图片，请切换模型或移除图片
diagnostics-invalid-response = 模型响应无效，具体原因未明。请使用 clew logs 查找日志，核对本轮的 model_attempt_failure 记录
diagnostics-deadline = 本次等待已达到期限；服务端是否停止未确认
diagnostics-config-invalid = 配置字段无效；检查字段、模型协议及容量，草稿保留
diagnostics-config-unreadable = 配置文件无法读取；成功重新加载前不能提交或恢复
diagnostics-config-conflict = 配置版本已变化；草稿保留，请重新加载并确认修改
diagnostics-config-busy = 另一个实例正在保存配置；等待完成后重试
diagnostics-config-protected = 配置路径受限或无法确认安全写入边界；检查文件位置和符号链接，使用仓库外的配置文件
diagnostics-config-credentials = 本机凭据写入失败；检查系统凭据存储，配置未保存，草稿保留
diagnostics-config-write = 配置文件写入失败；检查目录权限和磁盘空间，原配置保留
diagnostics-config-backup = 没有可恢复的有效备份；检查配置文件或明确新建
diagnostics-config-cleanup = { $reason }；新凭据清理失败，未引用凭据可能仍留在本机存储
diagnostics-probe-text = 普通问答
diagnostics-probe-tools = 工具往返
diagnostics-probe-capacity-invalid = 测试容量配置无效
diagnostics-probe-timeout = 测试超时；服务端是否停止未确认
diagnostics-probe-pass = { $kind }通过（仅本次样本）
diagnostics-probe-mismatch = { $kind }未满足预期；问答通过不能代替工具通过
diagnostics-probe-cancelled = 测试已取消；服务端是否停止未确认
diagnostics-probe-capacity = 测试请求超出配置容量；编辑实际窗口/输出预留
diagnostics-probe-failed = 测试执行失败；请检查模型配置
diagnostics-probe-no-result = 测试未返回结果
diagnostics-probe-discard-cancelled = 测试已取消，迟到结果未接受
diagnostics-probe-stale = 配置或凭据已变化，测试结果过期
diagnostics-config-structure = 配置结构无效：第 { $line } 行，第 { $column } 列
diagnostics-config-read = 无法读取配置：{ $path }

diagnostics-google-auth = Google 拒绝了当前凭据，请检查本接入的 Gemini API Key 或 Google ADC

diagnostics-google-permission = Google 拒绝本次访问，请检查当前模型和项目的权限

diagnostics-google-api-disabled = 当前项目未启用此接入所用的 Google API

diagnostics-google-project = Google 报告项目或计费配置问题，请检查本接入的项目

diagnostics-google-model = Google 无法在当前接入使用该模型，请检查模型 ID 和已选位置

diagnostics-google-request = Google 拒绝了请求格式或参数

diagnostics-google-blocked = Google 拦截了本次响应，对话轮未完成

diagnostics-google-incomplete = Google 没有返回完整响应

diagnostics-vertex-adc-missing = 未找到标准 Google ADC 来源，请为 Vertex AI 配置应用默认凭据

diagnostics-vertex-adc-invalid = 标准 Google 凭据来源无效或不受支持，请检查应用默认凭据

diagnostics-vertex-adc-token = Google ADC 未能提供访问令牌，请检查应用默认凭据

diagnostics-vertex-adc-retry = Google ADC 暂时无法刷新令牌，认证服务恢复后可重试

diagnostics-local-rejected = 本地配置、输入或 Hook 拒绝了本次操作；请检查本地提示和设置
