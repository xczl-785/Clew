# 模型服务选择与协议契约

本文拥有模型服务配置、选择、认证和协议接入的稳定行为；Agent循环、History与工具权限继续由既有领域契约拥有。当前实现阶段及联调证据见STATUS，不由本文判断。

## 配置和选择

- 启动目录config.json保存服务、命名profile及默认profile；不得从绑定目标仓库搜索。启动时读取一次，不在会话切换时重新读取，不将配置或密钥写入Thread。
- 服务保存API根地址、none或环境变量Bearer认证，以及受限的服务专有选项；profile保存模型ID、显式协议、实际窗口、输出上限/预留、压缩阈值与等待参数。
- 默认profile与`--profile`决定本次模型；显式profile不得和旧`--model`覆盖混用。未配置命名模型时保留原DeepSeek默认行为。
- 旧`--provider deepseek`明确选择内置DeepSeek，不受配置默认profile影响；与显式`--profile`冲突时失败，不静默忽略。
- 无效profile、地址、容量和协议明确失败，不自动换服务或协议。认证在创建新Thread前检查；托管空白页可在尚未提供云端key时打开。
- 主模型和自动压缩默认使用同一已解析profile，但分别持有请求实例。模型容量以客户端配置和服务实际窗口一致为条件，估算不冒充精确tokenizer。

## 空闲模型选择

- 托管TUI可用`/models`、`/model`或F4选择启动配置中的profile；显式TUI入口使用`--profile`，不把模型菜单命令发送给模型。
- 活动Turn拒绝切换，Esc仍请求当前Turn取消。当前profile确认是no-op；缺少认证/无效配置保留原选择并显示原因。
- 空白页选择不创建Thread；已有会话切换重开同一Thread、创建新Session并继续共用原工具执行域，旧执行资源不能因切换而被当作已退出。
- 选择仅在当前进程持有，切换会话不重置，不写config.json或持久Thread。展示快照保留草稿、历史阅读与观察偏好；新模型身份及上下文计量使用新实例的数据。

## 认证与传输

- none认证请求不发送Authorization，不要求用户配置占位key。Bearer仅在实际请求中发送，配置/错误/Trace不回显密钥。
- 本机loopback服务请求不被系统云代理转发；云服务保留正常代理环境行为。
- 连接与读取空闲超时由适配层执行，请求总期限、重试和取消仍由Agent执行。终止等待不等于服务或底层工具立即停止。

## Chat协议

- 发送系统指令、完整本地模型History及ToolSpec，工具结果用原ProviderCallId回传，不发送Agent内部CallId替代供应商身份。
- SSE按完整响应聚合正文或一个有序工具批次，同一帧的多个调用及跨帧参数碎片都不得丢失；批次整体通过身份/JSON及重复ID校验后才交给Agent。
- 明确终态和结束标记缺失、损坏JSON、未知调用类型、无效身份及重复ID形成协议失败，不接受截断结果。usage-only尾帧可更新计量，不追加工具或正文。
- 不把thinking等厂商选项发送给无关服务，不假定普通聊天成功即可支持工具调用。真实联调与确定性wire回归分别提供证据。

## Responses协议

- profile显式选择`responses`，发送完整本地History、instructions和函数工具；function_call_output使用原call_id。请求使用`store=false`，不依赖previous_response_id或服务端会话。
- 仅接受`response.completed`且status为completed的完整output；终态output是权威结果，已收到的增量身份、参数和正文必须与其一致。完整终态中的所有工具调用都必须保留。
- EOF、failed、incomplete、重复调用ID、畸形参数或矛盾增量明确失败，不提交部分批次。
- 当前支持关闭思考的assistant/output_text和function_call，发送reasoning.effort=none；refusal、reasoning项、签名及加密状态明确拒绝，不能在当前History中无损保存的状态不隐式丢弃。不请求summary/include等可选能力。

协议选择不自动探测或回退；其他协议与reasoning状态需独立实施和验证。
