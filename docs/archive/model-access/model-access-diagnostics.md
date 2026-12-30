# 模型接入错误反馈与修复引导

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

本文是已结束的接入错误反馈方案依据（traceback-only），保留分片设计与调查来源，不作为当前能力说明或待执行计划。当前动作及Deferred启动条件由[STATUS](../../STATUS.md)维护；已落地规则归[模型服务规则](../../../capabilities/model-services.md#行为规则)、[界面契约](../../contracts/INTERFACE_CONTRACT.md)，实现与验证证据见[模型服务能力](../../../capabilities/model-services.md)。下文“当前行为和信息丢失”是探索时的`bf37d02`基线，不用于判断后续E1/E2/E3是否实现；官方资料核对日期为2026-10-10。原设计与未知项保留用于追溯，不由本方案自动启动后续工作。

## 目标和范围

让用户知道哪次操作失败、有哪些确定证据、下一步可以检查什么，同时保留草稿、当前工作模型和配置事务。适用当前DeepSeek SDK、MiMo API SDK、MiMo Token Plan SDK及Custom Chat/Responses；不增加厂商、协议能力、自动跳转、账户查询或自动修复。未适配厂商只约束诊断不能假定所有服务具有相同错误语义。

此主题细化错误事实和展示，不改变Agent重试、取消、期限、历史事实或协议成功条件。厂商文档是分类依据，不是账号实测结果；错误体缺乏可靠信息时保留不确定性。

## 当前行为和信息丢失

| 操作 | 当前链路 | 缺口 |
| --- | --- | --- |
| 正式SDK调用 | `SdkModel`→`sdk_error`→`ModelError`→Agent→`TurnError`→TUI | HTTP细节被压成粗分类和固定文字，展示再仅保留分类 |
| Custom Chat/Responses | 私有HTTP适配器→`ModelError`→Agent→TUI | 保留HTTP数字但不读取错误体，难区分具体请求问题 |
| Custom草稿测试 | `ProbeProvider`→冻结草稿→正式模型/Agent→`DraftProbeView` | 错误统一建议检查协议、认证等；样本答案不匹配与连接失败缺少清楚层次 |
| SDK目录 | 后台发现/F5→`model_catalog::fetch`→管理器→选择器状态 | HTTP数字尚在，网络原因压成字符串；已有模型时缺少统一可见的后台失败信息 |
| 凭据准备 | 配置解析→凭据解析→`ModelSnapshot` | 缺失变量、本机密钥或平台错误主要通过字符串表达 |
| 配置保存 | `SaveProvider`→私有保存事务→ConfigStore→Provider | 版本冲突、字段校验、共享确认、凭据写入和文件失败混用字符串；`contains("共享")`还决定确认行为 |

核心证据：[`ModelError`](../../../src/model/mod.rs)、[`sdk_error`](../../../src/model/production.rs)、[Chat HTTP](../../../src/model/chat_wire.rs)、[Responses HTTP](../../../src/model/responses.rs)、[Agent失败转换](../../../src/agent/mod.rs)、[草稿探针](../../../src/model_probe.rs)、[目录](../../../src/model_catalog.rs)、[管理器](../../../src/model_management.rs)、[Provider状态展示](../../../src/tui/provider_configuration.rs)、[TUI用户错误](../../../src/tui.rs)。

目前稳定粗分类是Authentication、RateLimited、RequestRejected、Unavailable、InvalidResponse和DeadlineExceeded；Agent据此执行已有失败/重试规则。解析reason进入低敏感Trace，diagnostic进入TurnError，但用户界面和探针再次丢弃细节。这些事实说明问题跨越适配器和展示层，单改文案无法恢复被丢弃的信息。

## 已适配厂商差异

| 接入和证据 | 可准确表达 | 不应直接断言 |
| --- | --- | --- |
| DeepSeek官方错误表 | 401认证；402余额；400/422请求；429限速；500/503服务失败 | 未知400必然是模型ID错误 |
| MiMo API官方错误表 | 401需检查密钥/端点配对；402余额；403访问限制；421内容审核 | 403必然密钥错误，404必然模型不存在 |
| MiMo Token Plan | 独立密钥和端点；429可能频率限制或套餐额度 | 所有429等待即可恢复、可确定额度数字或重置时间 |
| Custom及覆盖地址 | 有界HTTP状态、可靠transport事实、明确结构化错误码 | 从模型名字或SDK枚举强套官方服务原因 |

依据：[DeepSeek错误码](https://api-docs.deepseek.com/zh-cn/quick_start/error_codes/)、[MiMo错误码](https://mimo.mi.com/docs/zh-CN/api/guidance/error-codes/)、[MiMo接入FAQ](https://mimo.mi.com/docs/en-US/quick-start/faq/api-integration)。以上是文档分类，不证明某账号失败的唯一原因。

厂商细分语义只应用于确认的官方端点和接入作用域。SDK允许地址覆盖，反向代理可能有自己的HTTP语义；Custom更不能因模型名含deepseek/mimo而被推定厂商。HTTP级通用事实与官方映射必须可分别使用。

## 推荐职责和数据边界

沿用现有错误范式补充安全详情，不另建通用Provider注册框架。

1. **适配器提取安全事实。** HTTP状态、稳定transport类别、被识别的厂商错误码以及有限长的安全参数类型。SDK和私有HTTP使用相同事实表达，目录也可复用事实提取。错误体读取有字节和期限上限，HTML、坏JSON、过大响应安全降级。
2. **应用层解释操作和修复动作。** 区分凭据准备、目录、生成、草稿测试和配置提交；附带服务/模型的稳定身份。映射到认证、访问限制、账户余额、请求限额、网络、超时、请求拒绝、协议和未知原因。没有确切模型拒绝证据时不输出“模型不存在”。
3. **界面只呈现安全结果。** 使用当前状态行和错误位置，显示操作、已知原因及下一动作；不恢复/models→configure跳转。指向既有`/configure`、F4、F5、Ctrl+O、Ctrl+R即可。
4. **配置事务返回结构化结果。** 共享修改确认是控制结果，版本冲突、校验、凭据存储和配置写入是不同失败；避免用错误字符串驱动确认。保留当前完整文档验证、版本锁、凭据回滚及影响范围。

第一阶段只贯通HTTP状态和稳定网络类别，不读取或展示供应商原始message/body，不保存原始请求、Authorization或URL查询参数。厂商错误码暂不采集；日后只有已识别且有明确用途的码才考虑有界读取，不以字符格式推定安全。request ID若日后展示，也必须独立限制格式与长度，不能把任意响应字符串当作安全值。Trace仍仅记录稳定类别/安全reason，不写厂商正文。

诊断详情从ModelError贯通到实时TurnError及草稿探针；粗ModelErrorKind和retryability保留原语义。不因展示出“限额”就在本主题调整重试。历史恢复继续依据已有失败分类，详细原因首先只保留内存；跨重启原因另选切片，不改History格式。

## 推荐切片

| 切片 | 实施范围 | 完成条件 | 工作量 |
| --- | --- | --- | --- |
| E1 安全事实贯通 | SDK、Custom Chat/Responses和目录的HTTP/transport事实；模型错误到实时TurnError/探针传递 | 当前支持路径不再丢HTTP事实；所有原重试与失败规则保持 | 中 |
| E2 当前厂商解释与统一提示 | DeepSeek、MiMo API/Token Plan映射；Custom保守；操作上下文和既有入口提示 | 原因不被HTTP过度推断，同类失败在测试/正式调用可理解 | 中 |
| E3 配置与目录结果边界 | 去除共享字符串控制；配置冲突/存储/发现结果分开 | “已保存但目录失败”不被表述成保存失败，草稿保护继续有效 | 小～中 |

三片都属于错误反馈主题；资料补全按另一方案单独实施。E1/E2连起来才形成首个用户可见闭环，E3不借机重写ConfigStore。

## 验收场景

- 官方DeepSeek402：提示账户余额问题，不引导修改协议；MiMo401：提示核对API/Token Plan密钥与端点。
- MiMo403：说明访问被拒绝及可能检查项；无细分code的Token Plan429保留“频率或套餐限额”歧义。
- Custom404：说明HTTP404并检查根地址/协议/模型ID，不确定宣称模型不存在；目录404也不证明Chat不可用。
- 缺本机key或环境变量：请求前拒绝，零网络调用，不创建Thread；远端401与本机存储写失败分别展示。
- 断网、连接失败、读取超时、整体期限和取消分别表达；结束本地等待不宣称远端已停止。
- SDK错误体、HTML、坏JSON、超大错误体包含假key、URL认证、用户消息时，Debug/TUI/Trace均不暴露这些内容。
- 草稿请求成功但回答非391：仍是本次样本不符合预期，不当成认证或连通失败，不改变测试通过标准。
- 保存成功而后台目录401：接入保留，已有模型/当前选择保留，分别说明保存与发现事实。
- 外部配置变化：草稿保留并引导Ctrl+R；共享修改列影响范围并要求原有确认。
- 503和429保留既有retryability；晚到、取消、版本及凭据变化结果继续失效。

现有证据可复用：`classifies_actual_stream_http_failures_and_retryability`、`sdk_wire_auth_failures_are_safe_and_missing_terminal_is_rejected`、Responses HTTP分类、草稿revision/冻结凭据、目录作用域、配置回滚和Runtime回退测试。探索中前两个本地wire测试各通过1项；没有真实云调用。

## 潜在扩展约束和未知

未适配厂商只要求保留“未知错误”“操作上下文”“协议/端点作用域”和安全字段边界。不要提前添加厂商switch、动态注册、任意错误模板、错误正文透传或自动账号切换。实际账号响应码、SDK所有错误形态及代理返回格式仍需确定性fixture覆盖；官方文档不能替代当前凭据实测。自动重试调整、账户查询、更多厂商、Responses思考和跨重启诊断均在本方案之外。
