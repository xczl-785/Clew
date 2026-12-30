# 可配置模型服务：目标架构与工作量评估

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务规则](../../../capabilities/model-services.md#行为规则)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

本文为2026-10-07接入评估的历史来源，方案选择及对应实施已结束，仅供追溯。后续管理、思考与交互已演进；旧DeepSeek包装与兼容参数按用户要求退役。当前规则见[模型服务规则](../../../capabilities/model-services.md#行为规则)，操作见[人工流程](../../guides/model-service-testing.md)，剩余项见[STATUS](../../STATUS.md)，验收见[归档](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-10-model-access-closure.md)。

当时的交付顺序为Chat接入→模型选择体验→Responses，以下“当前”“保留兼容”及工时均描述该评估基线，不是新任务或兼容门禁。依据：2026-10-07源码、锁定genai 0.6.5、用户提供的Strata接入文档及本地健康检查。本主题独立于interaction-redesign。

## 目标与使用体验

配置一次本地或云端模型服务，日常沿用现有启动方式；能够选择命名模型配置，清楚看到当前模型。服务不可用、认证失败、工具调用不兼容和上下文超限应有可理解反馈。本地无认证服务不要求用户填写假密钥；不会在本地服务失败后自动转到云端。已有DeepSeek路径保持可用。

本地健康检查已确认Strata在127.0.0.1:8081提供服务，模型qwen3.8-flash-next-iq2_xs、max_context262144、api_key false。普通Chat请求及SSE结构化工具调用探测已成功；Responses及完整Agent集成仍按阶段验证。健康字段证明部署配置，不证明长上下文质量。

## 当前基线与处置

| 责任 | 当前实现与证据 | 目标处置 |
| --- | --- | --- |
| Agent循环、历史提交、工具许可、取消/重试/恢复 | `src/agent/mod.rs`、领域契约与确定性测试 | 保留所有权与既有行为 |
| 供应商无关请求/回答/工具批次 | `src/model/mod.rs::Model`、`ModelRequest`、`ModelResponse` | 保留；首版不引入供应商session到核心 |
| 历史与工具schema转换、批次身份和参数校验 | `src/model/deepseek.rs::to_genai_request`、`map_provider_turn` | 提取为共享模型适配逻辑，保留provider_call_id因果及原测试 |
| 服务地址/认证/协议与专有thinking参数 | DeepSeek客户端固定adapter和SDK默认地址，主入口要求DEEPSEEK_API_KEY | 改为显式配置与验证；DeepSeek专有选项只属于该服务 |
| HTTP/SSE与协议转换 | genai 0.6.5 | 复用；通过本地mock服务器验证真实wire行为，出现具体不适配时再替换该机制 |
| 上下文/输出预留/压缩阈值/请求计时 | `src/main.rs`常量与`execution_limits` | 按选中模型解析策略，不沿用100万token默认去推断本地容量 |
| 主模型及压缩模型装配 | main的显式CLI/恢复与managed TUI重复创建DeepSeekModel | 统一已解析配置和构建路径；压缩默认跟随选中模型，独立实例 |
| TUI显示 | TuiMetadata没有模型身份 | 增加只读模型信息投影，优先在会话信息区展示，维持底部输入布局 |

这次多入口共同增加模型策略，是原STATUS中“组合根收敛”重新评估的具体触发依据；只收敛模型相关装配，不借机重构整个main。

## 目标责任与配置

应用配置拥有服务和模型配置的加载、选择及校验；应用组合入口生成一次不可变的已解析模型配置，创建主模型和压缩实例，并将模型身份交给TUI。model层通过genai完成协议转换、单次传输、响应聚合、usage和稳定错误映射。Agent继续决定工具执行、History提交、取消、重试和自动压缩。

三个概念分开，但放在现有一个config.json中维护，不建立插件/动态厂商注册平台：

- 服务：API根地址、认证（none或环境变量Bearer）、有限的服务专有请求选项。
- 命名模型配置：引用服务、远端模型ID、显式协议、上下文容量、输出上限/预留、压缩阈值和必要等待参数。
- 应用选择：默认模型配置及本次启动选择；压缩默认用同一配置，后续真实需求出现时才增加独立压缩选择。

协议显式选择chat_completions或responses，不从模型名称猜测，不在失败后隐式换协议或服务。SDK的AdapterKind只是该选择的实现映射，不进入核心Model/History。

配置中不存真实密钥；本地服务可显式none。输出上限与预留必须匹配，压缩阈值应小于可用输入容量，配置失败在创建新Thread之前报告。保留当前配置从启动目录读取、不从绑定目标仓库搜索的边界。

现有DeepSeekModel公开入口仍保留兼容包装，调用共享实现；避免删除已有库消费者、示例及估算能力。可采用一个ConfiguredModel实现Model，内部配置不同SDK适配器，延续现有Agent泛型；不为运行时选择先改造核心为dyn Model。

## 协议与状态边界

Chat/Responses在model层独立映射，尽量复用genai的统一ChatRequest和流结果。Responses首版使用完整本地History、显式store=false，不使用previous_response_id作为会话真相，不改变Thread日志格式。

首版支持文本与function calling。需验证系统指令、多个调用顺序、tool_call_id/call_id回传、JSON参数分片、终止事件、usage及错误分类。思考模式、reasoning item/签名跨轮续接、远端会话托管不是这次默许支持的能力；遇到必须携带这些状态的模型，需要明确扩展边界，不能丢弃后宣称完整兼容。

库源码提示OpenAI兼容adapter会先取得API key；AuthData::None不是可直接假定可用的无认证路径。优先用已有请求覆盖能力实现不发送Authorization，并以mock服务器检验最终headers；不把假密钥作为用户配置要求。

估算仍通过Model接口提供保守近似，界面明确Estimated/Hybrid，Provider usage作为计量锚点；不承诺新模型的精确tokenizer。真实256K应由服务确认，模型权重标称容量不替代部署配置上限。

## 小范围对抗检查与验收

| 场景 | 期望结果 |
| --- | --- |
| 配置本地模型并照常启动 | 使用所选服务，显示模型身份，主模型及压缩均不悄悄调用DeepSeek |
| 不需要认证的服务 | 请求不要求或发送用户密钥；none认证有wire测试 |
| 服务未启动/认证失败 | 明确错误，可取消等待，不自动换云端或协议 |
| 模型返回工具调用 | schema/身份/JSON校验后沿现有循环执行，Output准确配回 |
| SSE缺终止/坏参数/重复调用ID | 明确协议失败，不把不完整结果当成功 |
| 恢复历史后使用较小窗口 | 用当前模型重估上下文，按已有策略压缩或明确失败，不静默截断历史 |
| Responses需要额外reasoning状态 | 不丢弃必要状态后继续；明确当前支持范围并重新评估适配 |
| 修改启动配置/以后模型切换 | 只在清楚的会话边界生效，不改变运行中请求的配置快照 |

## 工作量与交付顺序

下列是按一名熟悉工程的开发者估算的有效工程工时，包括代码、相关回归与文档，不是实际日历或自动执行时间承诺。尚未启用服务的联调时间单列；范围细化后会修订。

| 结果 | 主要工作 | 粗估 |
| --- | --- | --- |
| A：可配置Chat接入 | 配置/选择、无认证、自定义地址、共享适配与DeepSeek兼容、主模型/压缩装配、容量策略、当前模型显示；wire与多入口回归 | 10–16小时，2–3个可验收切片 |
| B：Responses接入 | 显式协议映射、工具调用完整往返、流聚合/终止/usage/错误、stateless历史与压缩/恢复回归 | 6–12小时，1–2个切片 |
| C：TUI便捷模型选择 | 命名模型列表、当前选择、空闲状态下切换边界、草稿及阅读位置处理；不在活动Turn中替换客户端 | 4–8小时，1个独立切片 |
| D：本地服务联调 | 服务启动后的普通回答、仓库工具闭环、取消/慢响应、容量及摘要效果 | 2–4小时基线；具体协议偏差另计 |

A+B约16–28小时，为中等规模跨模块改造；包含C+D约22–40小时。假设现有genai两种协议能通过wire契约测试，且模型不要求新增跨轮reasoning状态。若发生SDK不兼容或reasoning必需状态迁移，这部分超出上述基线，应先重新评估，不扩大成未经选择的Harness改造。

推荐先A，用本地模型或mock闭环后进入B；C服务于日常体验，可在A后优先于B。首轮默认配置沿用原启动方式，不要求每次输入地址和认证参数。明确配置/启动选择属于首版，TUI热切换不作为首次接通的隐含前置。

## 已核对的外部依据

- 锁定genai 0.6.5的[自定义服务示例](https://github.com/jeremychone/rust-genai/blob/v0.6.5/examples/c06-target-resolver.rs)：endpoint、auth和adapter可以显式替换。
- 锁定版本的[Responses实现](https://github.com/jeremychone/rust-genai/blob/v0.6.5/src/adapter/adapters/openai_resp/adapter_impl.rs)：Responses映射及默认store=false；支持存在不等于本工程已完成集成或第三方兼容验收。

分析阶段只读检查；用户随后明确授权代码实现、subagent分工与真实本地模型测试。操作与验证结果由STATUS及model-service-testing承接，不把直接API探测当作完整Agent验收。
