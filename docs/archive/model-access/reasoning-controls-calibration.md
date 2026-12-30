# 思考开启、档位与能力获取：外部校准

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

检索日期：2026-10-09。本文为已结束的外部校准记录，仅保存当时事实、反例与建议；Chat思考方向随后已落地，本文不再作为下一轮实施输入。外部接口事实有日期边界，不保证永久有效。当前限制归[模型服务规则](../../../capabilities/model-services.md#行为规则)，剩余项见[STATUS](../../STATUS.md)，验证见[归档](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-10-model-access-closure.md)。调研阶段本身未调用用户模型API、未测试真实档位、未修改实现或凭据。

## 原问题与待检验模型

目标是同一模型管理流程提供可靠的思考设置。待检验的假设包括：开关加统一低/中/高即可；SDK能给出支持档位；模型列表只提供ID；自定义传额外JSON便可工作。外部证据必须能改变这些判断。输出长度、模型质量排序、其他厂商接入不替代本次问题。

## 外部事实与边界

| 来源 | 已确认事实 | 对本问题的影响 |
| --- | --- | --- |
| [DeepSeek思考文档](https://api-docs.deepseek.com/guides/thinking_mode/) | Chat有独立开关及effort控制，当前原生档位为low/high/max，默认开启且采用high；部分其他名称会合并映射。携带工具时须回传全部相关历史推理内容，不只工具调用当前步 | 显示真实有效档位，不能把别名当不同强度；开启涉及历史事实与回传 |
| [DeepSeek模型列表](https://api-docs.deepseek.com/api/list-models/) | 文档声明模型元数据含effort.supported_levels及default_level，也含显示名、窗口与输出上限；这些字段是可选扩展，档位列表不包含关闭项 | 可以动态获取档位与默认值；缺字段不是不支持，默认档仅描述思考开启后的选择 |
| [MiMo深度思考](https://mimo.mi.com/docs/en-US/quick-start/usage-guide/other/deep-thinking) | 当前所列文本模型支持启停且默认开启；带工具的相关assistant历史必须回传推理字段，否则可能400；思考与最终回答共享输出额度 | 开关与保存/回放要共同落实，思考预算不能等同最终回答长度 |
| [MiMo Responses](https://mimo.mi.com/docs/en-US/api/chat/responses) | 当前文档明确：关闭值关闭思考，其他可接受effort值的思考行为相同，暂不区分强度 | 接受多种字符串不证明有多个真实档位；不能给MiMo制造低/中/高 |
| [MiMo模型列表](https://mimo.mi.com/docs/en-US/api/model/list-models) | 公布的返回结构仅描述模型ID、对象类型和归属，没有档位元数据 | 不能按DeepSeek的扩展字段假设其可自动获取档位；Token Plan实际端点返回结构仍待验证 |
| [Claude effort](https://platform.claude.com/docs/en/build-with-claude/effort) | effort影响整体响应工作量，可在思考未开启时生效，并非严格token预算；支持档位按具体模型变化 | 开关、工作量提示和预算是不同维度，不能用一个布尔加固定三档覆盖所有厂商 |
| [Gemini思考](https://ai.google.dev/gemini-api/docs/generate-content/thinking) | 不同模型系列分别使用离散等级或token预算；一些模型不能关闭，预算可能是引导而非绝对硬限 | 能力需说明是否可关闭、是否有动态模式、预算范围与含义 |
| [OpenCode模型配置](https://opencode.ai/v2/docs/models) | 从目录、集成及用户配置生成model-specific variants；未知variant报错；兼容服务可配置推理字段，并在历史回放恢复它 | 统一交互可以采用模型级可选配置，不必复制多个模型；自定义需明确映射和回放能力 |
| [OpenCode TUI](https://docs.opencode.ai/docs/tui/) | 思考内容可见性独立于实际推理能力设置 | 展示开关不能充当启用开关 |
| [OpenRouter工程示例](https://openrouter.ai/blog/tutorials/how-to-test-tool-calling-accuracy-in-ai-agents/) | 模型目录支持某参数不一定代表每个路由端点支持；默认路由可能忽略参数，示例用require_parameters限制路由 | 兼容网关需按实际服务路线判断，成功响应不能证明档位被执行 |

官方文档用于证明接口声明，不证明效果提升或所有账户/代理实现一致；OpenCode是外部产品选择，不视为行业共识；OpenRouter示例用于反证路由透传假设，不据此推断所有网关。较旧MiMo故障讨论只用于发现疑点，结论以当前官方Responses说明为主。

## 主张逐项校准

| 原主张 | 状态 | 校准后的形式 |
| --- | --- | --- |
| 所有模型都应提供关/低/中/高 | Rejected | 根据实际模型提供启停、有效离散档位或预算；不能关闭的模型不提供假开关 |
| 模型列表无法获取档位 | Modified | DeepSeek已声明支持丰富元数据；MiMo文档未提供同类字段，没有通用保证 |
| SDK的统一effort枚举就是模型能力清单 | Rejected | 枚举是传参表达的并集，服务端支持范围另行确认 |
| API接受参数即可证明档位有效 | Rejected | MiMo明确合并多值行为，网关也可能忽略参数；取值兼容与真实控制分别记录 |
| 开启思考只需要发送enabled | Rejected | 还必须捕获、保存和按协议回传状态，完成工具、多轮、恢复与回切边界 |
| SDK与自定义可以共享设置流程 | Supported | 共享能力说明与用户策略；请求映射和状态编码按具体服务/协议处理 |
| API与Token Plan可以共用发现结果 | Unresolved | 服务端点、账户可用模型与实际元数据未做比较；现阶段分别获取和缓存 |

## 本机SDK及当前工程核对

锁定genai 0.6.5的ChatOptions提供reasoning_effort、extra_body、推理捕获选项；ReasoningEffort同时表达关键词和Budget。ChatMessage.with_reasoning_content及签名相关构造支持回传。已核对本机SDK源码，不能把这些方法的存在当成每个厂商都支持。

[SDK模型列表API](https://docs.rs/genai/0.6.5/genai/struct.Client.html#method.all_model_names)返回`Vec<String>`，没有保留丰富能力对象；因此不能靠调用该方法获取DeepSeek档位。需要显式读取并校验元数据，或使用有来源与版本的能力定义。

工程当前SdkModelConfig只允许关闭思考，complete_turn拒绝推理状态；自定义亦未完成无损推理续接。SDK自身能处理字段不代表应用History和Thread能保存。此处是实际前置缺口，不是表单开关缺失。

## 对下一轮的建议

用户已接受以下方向并授权实施。当前切片先覆盖DeepSeek/MiMo及明确声明的自定义Chat，Responses opaque状态和其他厂商预算控制后续分别验证：

1. **先形成模型级能力说明**：是否支持启停/强制开启/动态模式，有效档位与默认档，是否支持独立预算及范围，数据来源和回传规则。区分服务声明、适配器可映射和工程可恢复三层。
2. **获取按实际接入定位**：以backend、端点、模型ID和协议为作用域。优先解析服务已声明元数据；缺失时用经过核对的厂商/模型定义；未知自定义服务保留未知，并允许明确配置支持范围和字段映射。网络/鉴权失败不得变成“不支持”或覆盖已有有效资料。
3. **共享交互，不硬造统一档位**：DeepSeek显示关闭及其真实档位；MiMo先提供启停，不把同义effort字符串作为强度档位。预算只对支持模型显示。服务默认与明确关闭有不同语义，必须分开；显示思考正文另设偏好。
4. **设置属于模型运行策略**：保存于现有模型profile，不用共享服务extra_body代替全部思考策略；主推理、压缩、测试在冻结快照内明确各自策略。编辑、临时选择、默认和应用更新继续沿用现有边界，不建第二套配置所有者。
5. **实现先确保续接**：先在DeepSeek/MiMo Chat覆盖状态捕获、工具及后续Turn回传、持久恢复，再开放可用控制；SDK完整JSON与自定义SSE都要保留状态。Responses的reasoning项/加密状态、其他协议签名分别验证，不因开启Chat就宣称全部支持。

外部metadata或SDK能发送的取值不自动成为界面可用项；还需本工程能够正确保存、恢复并发送该状态。

## 尚待验证

- DeepSeek实际账号/代理是否返回所述可选字段；MiMo API和Token Plan各自的发现接口与返回结构。
- 缺字段的自定义服务应如何声明兼容方言及有效档位，声明与真实行为不符时如何反馈。
- 从非思考旧工具历史开启、关闭后再开启、跨厂商回切时哪些状态可复用或必须隔离。
- 思考开启后的输出额度、期限与压缩策略；推理内容的持久化和展示边界。没有在本轮进行效果或预算测量。

调研本身未修改实现；用户随后已授权Chat思考切片。实际落地与验证只看STATUS和稳定契约，不从本文推定已完成。
