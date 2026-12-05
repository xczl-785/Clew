# Gemini 原生接入

本阶段交付 Google Gemini Developer API 的 Key；同一原生协议的 Google Vertex AI 标准 ADC 在下一阶段接通。两端共用原生无状态 GenerateContent REST／SSE，不使用 OpenAI 兼容路由、额外语言运行时或服务端对话指针。在 Google 推荐新项目使用 [Interactions](https://aistudio.google.com/docs/interactions-overview) 的当下，首版沿用仍支持的 GenerateContent，是为了让 CBA 继续持有历史、工具和恢复。保留原有工具权限、发送和取消；首版只承诺文本与函数工具，不宣布图像、服务内置工具或独立思考档位已支持。

## 接入与验收步骤

- Gemini API：现有「模型与接入 → 服务」或 TUI `/configure` 选择 Gemini Developer API，使用 AI Studio 管理的 Key。Key 经现有本机保护引用保存；受支持的显式环境引用沿用本机配置规则。推理及显式目录使用固定 Google API 端点；保存／重开设置／选模型不发生成探测。
- 保存后从该接入选择有来源的参考模型，或手填 Google 的实际模型 ID，再用现有模型选择器明确选用。Developer 的目录由明确操作读取；是否出现在目录不保证当前账号/项目能生成。目录读取失败不移除原模型。选用和保存不改变另一个实例或默认选择。
- 直接送普通任务。文本流、工具执行和停止使用普通对话路径；可操作的 Google 错误指向发生故障的原接入，不猜测凭据或剩余额度。修好再继续原对话，CBA 不从头自动重做已经落盘的工具。真实失败回执不是账户健康探测。
- 断开移除该接入与它的模型和相关默认引用，历史不删，其他接入不动。不会删除或撤销 Google 共享凭据；重加同名接入是新 ID。

成批工具与其有序 Google Parts 在接受后同行持久化。签名原样保留在对应 Part，不用于展示／日志，也不从另一个服务、模型或凭据套用。CBA 本地 Call 身份和 Google 可选的 functionCall.id 各司其职：后者仅在有值时用于原生 functionResponse；工具结果依原调用顺序投影，不按完成时间或工具名称猜配对。跨来源走已有的可移植正文与真实工具事实，不伪造签名或把隐藏推理转给另一服务。

## 来源与验证边界

[Developer GenerateContent](https://aistudio.google.com/api-reference/generate-content) · [函数调用与签名](https://aistudio.google.com/docs/function-calling?generate-content=true) · [显式模型目录](https://aistudio.google.com/api-reference/models) · [Vertex 原生请求](https://docs.cloud.google.com/gemini-enterprise-agent-platform/reference/rest/v1/projects.locations.publishers.models/streamGenerateContent) · [标准 ADC](https://docs.cloud.google.com/docs/authentication/application-default-credentials)

Developer 阶段技术检查：真实 Agent＋本机 SSE 启动普通任务，接受签名 Call 后确实只执行一次，到第二请求按原 ID 带回工具结果；另核并行同名工具关联、取消中间流、307 不转发、真实失败结构归类、跨源不回放原生签名及 JSONL 冷重开。Rust 桌面配置进程验证独立接入新增、显式模型选择、无保存探测、保护协议/端点及精确断开。

交互检查：Mac 无窗口浏览器实际 renderer 验保存、可见候选、目录错误保留与窄窗；真实 TUI PTY 执行 `/configure` 后进入 Developer 表单，看到 Key、模型 ID 与官方参考，未输入实际 Key 或发送问题。保存的事务与选择行为由隔离 controller/stdio 测试闭合，不把半屏无窗口测试称为原生桌面验收。

隔离测试只有明确引用的回环／合成身份，没有查真实用户凭据、开真实 Google 服务、测试项目权限/费用，或把样例数据作为可用性声明。Mac 没有开启可见验证窗；Windows、真实厂商账号及供应商服务需要另验。
