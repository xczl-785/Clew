panel-confirm = 确认操作
panel-files = 配置文件
panel-file-opened = 已打开文件；保存后r重新加载
panel-file-loaded = 配置已加载；当前工作模型保持不变
panel-file-conflict = { $error }；r重新加载后复核
panel-file-restore-confirm = 确认恢复上一次有效备份？本次文件更改保留为备份/坏文件，当前模型实例不会自动变化。
panel-file-empty-confirm = 确认新建空配置？会清空服务、模型、默认和工具设置；原文件有备份，坏文件另行保留。
panel-file-accepted = 文件结构已接受
panel-file-writable = 应用可写；绑定仓库写入禁止
panel-file-body = { $status }

    唯一配置文件：
    { $path }

    { $details }
    { $permission }

    o打开系统编辑器（保存后r重载）
    r重新加载 · b恢复备份
    n明确新建空配置 · Esc返回
    ↑↓/PgUp/PgDn滚动
panel-confirm-hint = Enter确认 · Esc取消
panel-file-hint = o打开 · r重载 · b恢复 · n新建 · Esc返回
panel-session-recovery = 会话恢复失败：{ $error }；/sessions 重新打开或 /new 新建
panel-model-removed = 当前模型配置已移除；/models 选择或修复后才能发送新问题
panel-config-rejected = 配置文件未接受；旧设置保留：{ $error }
panel-config-pending = 配置更新待应用；当前运行保持原快照，空闲后 /models 选择当前模型并确认
panel-tools-restart = 工具调度设置已修改；重启后生效，当前执行域保持
panel-model-title = 选择工作模型
panel-thinking-title = 选择思考
panel-model-feedback = 模型选择反馈
panel-model-no-match = 没有匹配模型
panel-capability-unknown = 能力未知
panel-model-search = 输入模型或接入名称…
panel-search-prefix = 搜索：
panel-protocol-unknown = 未知协议
panel-tag-chatgpt = [使用ChatGPT计划]
panel-tag-inapplicable = [不适用]
panel-tag-credentials = [缺凭据]
panel-tag-current = [当前]
panel-tag-unconfirmed = [能力未确认]
panel-model-hint-usage = ↑↓选择 · Enter继续 · F5刷新 · Ctrl+U额度管理 · Esc返回 · F6采用自动预算
panel-model-hint-refresh = ↑↓选择 · Enter继续 · F5刷新资料 · Esc返回 · F6采用自动预算
panel-model-hint = ↑↓ 选择   Enter 继续   Esc 返回
panel-thinking-hint-long = ↑↓选择 · Enter使用并回对话 · Esc返回模型
panel-thinking-hint = ↑↓选择 · Enter使用 · Esc返回
panel-model-problem = { $error }

    Enter/Esc返回选择 · n明确在新对话使用
panel-policy-off = 关闭
panel-policy-service = 服务默认（可能开启）
panel-policy-default = 开启 · 模型默认档
panel-policy-level = 开启 · { $effort }
panel-catalog-time-unknown = 目录更新时间未知
panel-catalog-clock = 目录时间无法比较（本机时钟变化）
panel-catalog-seconds = 目录更新于{ $count }秒前
panel-catalog-minutes = 目录更新于{ $count }分钟前
panel-catalog-hours = 目录更新于{ $count }小时前
panel-catalog-days = 目录更新于{ $count }天前
panel-catalog-official = { $time } · 官网核对2026-10-13
panel-field-issue = 资料问题 { $index }/{ $total }：{ $issue } · PgUp/PgDn查看
panel-catalog-refreshing = { $service }：正在刷新模型资料…
panel-catalog-fetching = { $service }：正在获取模型…
panel-catalog-retry-error = { $service }：{ $error }；F5重试
panel-catalog-error = { $service }：{ $error }
panel-catalog-small = { $service }：{ $count }个模型上下文容量不足，未加入工作列表；F5刷新
panel-catalog-empty = { $service }：暂无可选模型；F5获取
panel-catalog-unfetched = { $service }：尚未获取模型；F5获取
panel-capability-summary = { $source } · 可用档位：{ $levels } · 默认档：{ $default }{ $note }
panel-capability-unavailable = { $source } · 能力未知
panel-levels-unknown = 无/未知
panel-level-undeclared = 未声明
panel-budget = 预算 上下文{ $context }/输出{ $output } · 上限 { $context_limit }/{ $output_limit }
panel-limit-unknown = 未确认
panel-source-catalog = 目录
panel-source-official = 官网参考
provider-reloaded = 已重载，保留修改字段；请复核后保存
provider-bound = 已选择该连接；请用/models选择模型，工作模型未自动改变
provider-shared-confirm = 本次尚未保存；共享接入修改影响 { $count } 个模型，确认后再次保存：
    { $models }
provider-version-conflict = { $error }；Ctrl+R重新加载，保留修改字段后复核
provider-discard-exit = 再次Ctrl+Q放弃草稿并退出；其他键继续编辑
provider-discard-back = 再次Esc放弃草稿；其他键继续编辑
provider-title = 配置模型服务
provider-profile-title = 选择要配置的模型
provider-siwc-title = ChatGPT账号 (SIWC)
provider-custom-title = 自定义模型服务
provider-search = 输入服务名称…
provider-accounts = 账号连接
provider-no-match = 没有匹配的服务
provider-add-model = 添加模型
provider-hint = ↑↓选择 · Enter编辑 · F4断开/删除 · F8隐藏/显示 · Ctrl+O文件 · Esc返回
provider-siwc-hint = ↑↓选择 · Enter执行 · O授权浏览器 · U额度管理 · R刷新 · Esc返回/取消
provider-custom-hint = Tab切字段 · Ctrl+S保存 · Ctrl+K清密钥 · Ctrl+R重载 · Esc返回
provider-submit-hint = Enter提交 · Esc返回
provider-edit-hint = Enter编辑 · Esc返回
provider-scroll-feedback = PgUp/PgDn滚动反馈 · { $hints }
provider-probing = 正在测试连接…
provider-config-unread = 配置未成功读取，草稿保留
provider-service-deleted = 接入已删除，草稿保留；请重新添加
provider-type-changed = 接入类型已变化，草稿保留；请重新打开该接入
provider-model-deleted = 模型已删除，草稿保留；请重新添加
provider-digits-notice = 容量只接受纯数字（0–9）
provider-key-required = 请输入API key
provider-name-required = 请输入接入名称
provider-model-required = 请输入远端模型ID
provider-digits-required = 容量只接受纯数字
provider-number-large = 容量数值过大
provider-context-invalid = 上下文长度必须大于最大输出长度，且两者都大于0
provider-reserve-invalid = 上下文不足以保留已有输出预留；Ctrl+O打开配置文件调整
provider-name = 接入名称
provider-api-url = API根地址
provider-api-key = API key（留空保留原值；Ctrl+K清除）
provider-model-id = 远端模型ID
provider-protocol = 接口协议
provider-protocol-chat = OpenAI Chat Completions
provider-protocol-responses = OpenAI Responses
provider-context = 上下文长度
provider-output = 最大输出长度
provider-default-context = 默认256k
provider-default-output = 默认4k
provider-test = [ 测试连接 ]
provider-save = [ 保存 ]
account-cancel = 取消等待
account-browser = 重新打开授权浏览器
account-verified = 已验证账号（未提供邮箱）
account-select = 选择连接编号 { $id } · { $email } · { $identity }/{ $plan }
account-add = 添加另一份连接
account-reauth = 重新登录 / 授权计划使用
account-disconnect = 断开连接（保留配置和历史）
account-refresh = 刷新连接状态
account-acknowledge = 知道了：使用你的ChatGPT计划
account-separate = ChatGPT账号与API key接入分别保存
account-connection = 连接编号 { $id } · { $email }
account-status = 身份：{ $identity }    计划使用：{ $plan }
account-incomplete = 连接尚未完成身份验证，请继续登录
account-choose = 选择已保存连接，或使用Continue with ChatGPT添加连接
account-loading = 正在读取连接状态…
account-plan-notice = 使用你的ChatGPT计划，可在ChatGPT设置中管理
account-signed-in = 已登录
account-authorized = 已授权
account-not-authorized = 未授权
account-signed-out = 未登录
account-unavailable = 不可使用
account-login-needed = 需要重新登录
account-refresh-uncertain = 刷新结果不确定
account-reconnect = 需要恢复连接
account-manage-usage = 额度管理
panel-note-suffix = { " " }· { $note }
panel-detail-lines = { $first }
    { $rest }

panel-budget-modes = 上下文：{ $context } · 压缩：{ $compaction } · 已保存窗口来源：{ $source }

panel-budget-auto = 自动

panel-budget-manual = 手动／旧配置保留

panel-source-fallback = 客户端兜底

panel-budget-context = 上下文

panel-budget-output = 请求输出

panel-budget-compaction = 压缩点

panel-budget-output-limit = 输出上限

panel-budget-source = 窗口来源

panel-budget-context-limit = 上下文上限

panel-model-manual = 手动

panel-model-manage = F5 刷新资料   F6 采用自动预算

panel-model-manage-usage = F5 刷新   F6 自动预算   Ctrl+U 额度管理
provider-lifecycle-saved = 接入设置已保存；正在运行的任务继续使用原配置。
provider-delete-confirm = 断开此接入并移除其关联的{ $count }个模型？对话历史保留。
    { $affected }
provider-delete-changed = 配置已变化，请重新选择接入并核对后删除。
provider-delete-title = 断开服务
provider-delete-hint = Enter 确认断开 · Esc 取消
provider-key-cleared = 保存时将清除已有认证绑定；空密钥请求不发送认证。
provider-hidden = 已隐藏

provider-vertex-required = 请输入资源项目 ID 和位置。
provider-vertex-project = 资源项目 ID
provider-vertex-location = 位置（默认 global）
provider-google-model = 模型 ID（可选；保存后也可添加）
provider-google-local-save = 仅本地保存。填写官方模型 ID 可注册，不自动选为默认。
provider-google-reference = 官方参考：{ $model } · { $url } · 不代表访问权限
provider-google-hint = Tab 切字段 · Enter 本地保存 · F5 显式读取 Developer 目录 · Esc 返回
provider-vertex-hint = Tab 切字段 · Enter 本地保存 · Esc 返回
provider-vertex-local-save = 使用标准 Google ADC；保存不会验证访问权限，也不会改动凭据。
provider-vertex-disconnect = 不会删除本机 Google ADC。

provider-vertex-auth = 认证方式（←/→ 切换；保存后固定）
provider-vertex-auth-adc = Google ADC
provider-vertex-auth-key = API Key
provider-vertex-key-local-save = 使用 Console 中绑定服务账号的 Key；仅本地保存，/models 选择模型。
