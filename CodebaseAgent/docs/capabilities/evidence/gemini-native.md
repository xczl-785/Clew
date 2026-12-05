# Gemini 原生接入

CBA 有两个独立 Google 接入：Gemini Developer API（Key）和 Google Vertex AI（标准 ADC 或 Cloud Console 授权 Key）。两个接入共用原生无状态 GenerateContent REST／SSE，不使用 OpenAI 兼容路由、额外语言运行时或服务端对话指针。在 Google 推荐新项目使用 [Interactions](https://aistudio.google.com/docs/interactions-overview) 的当下，首版沿用仍支持的 GenerateContent，是为了让 CBA 继续持有历史、工具和恢复。保留原有工具权限、发送和取消；首版只承诺文本与函数工具，不宣布图像、服务内置工具或独立思考档位已支持。

## 接入与验收步骤

- Gemini API：现有「模型与接入 → 服务」或 TUI `/configure` 选择 Gemini Developer API，使用 AI Studio 管理的 Key。Key 经现有本机保护引用保存；受支持的显式环境引用沿用本机配置规则。推理及显式目录使用固定 Google API 端点；保存／重开设置／选模型不发生成探测。
- Google Vertex AI 的 ADC 方式：在同一设置页或 TUI `/configure` 选择 Google Vertex AI，填写实际资源项目 ID 和位置（默认展示 `global`，可改为模型支持的实际位置）。个人开发先在操作系统的标准位置配置 [`gcloud auth application-default login`](https://docs.cloud.google.com/docs/authentication/set-up-adc-local-dev-environment)，不是只运行 `gcloud auth login`；应用也沿用其进程继承的官方 ADC 查找链。不要求 Key，不替用户执行登录，不改 Google CLI、不搜 shell 配置。GUI 点图标能访问标准位置的本机 ADC，不承诺继承终端里临时的环境变量。资源项目/位置和 ADC 的 quota project 是两件事；显示已配置不是已经取得令牌、获项目授权或验证计费。
- 保存后直接回到聊天，通过现有模型下拉或 TUI `/models` 选用该接入的随版模型。旧接入不需要重连。现有工作模型和启动默认不动；自建模型仍可添加，也不会被同 ID 的随版条目覆盖。Developer 可在「模型」中手动刷新服务真实目录；Vertex 不发同类查询。已知失败在实际发出一轮后显示，可回原接入修改。
- 直接送普通任务。文本流、工具执行和停止使用普通对话路径；可操作的 Google 错误指向发生故障的原接入，不猜测凭据或剩余额度。修好再继续原对话，CBA 不从头自动重做已经落盘的工具。真实失败回执不是账户健康探测。
- 断开移除该接入与它的模型和相关默认引用，历史不删，其他接入不动。不会删除或撤销 Google 共享凭据；重加同名接入是新 ID。

普通 Vertex 轮内冻结 ADC 来源，续期或自动重试不重新选择身份。标准本地个人 ADC 变更由下一轮重新读取；不为其他来源伪造跨轮可比较身份。没有运行中的采样作用域时，保留配置或空闲会话不会一直续期。其他标准 ADC 仍可处理普通请求，但无法确认原身份时沿用本地标题，不另发自动拟题请求。本批次不让两种 Google 接入被隐式当成切到小模型时的旧端压缩来源。停止的是本地等待与后续采样，不声称已经发出的请求在 Google 服务端立即撤销。

成批工具与其有序 Google Parts 在接受后同行持久化。签名原样保留在对应 Part，不用于展示／日志，也不从另一个服务、模型或凭据套用。CBA 本地 Call 身份和 Google 可选的 functionCall.id 各司其职：后者仅在有值时用于原生 functionResponse；工具结果依原调用顺序投影，不按完成时间或工具名称猜配对。跨来源走已有的可移植正文与真实工具事实，不伪造签名或把隐藏推理转给另一服务。

## Vertex API Key

在同一 Google Vertex AI 新增入口选择 API Key。使用 Google Cloud Console 标准项目中，已勾选通过服务账号认证并绑定服务账号的授权 Key；不是 Gemini Developer Key，也不承诺任意未绑定的普通 API Key 可用。无需填写项目或区域。保存后在对话中直接选择该接入的模型；需要其他型号时才手填实际模型 ID。编辑该接入可替换 Key，不改认证方式；实发请求失败后可回原接入修复，不自动换 ADC、不探测模型目录、不另开 Express 配置。

官方[标准项目配置](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/start/api-keys?usertype=standard#make-your-first-api-request)直接引向[Key quickstart](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/start?usertype=apikey#rest)，REST 示例使用不含 project/location 的全球 publisher 路径。官方[认证说明](https://docs.cloud.google.com/gemini-enterprise-agent-platform/machine-learning/authentication#api-keys)同时列出流式方法；采用 Google 推荐的[请求头](https://docs.cloud.google.com/docs/authentication/api-keys-use)，不把 Key 写入 URL。固定版 [google-cloud-auth 1.19.0](https://github.com/googleapis/google-cloud-rust/blob/e24ad834c5625ad15769f16f47c2f8a148848366/src/auth/src/credentials/api_key_credentials.rs#L101-L109) 的 Key builder 给出相同的敏感头，现有原生 transport 已可承载，不加 SDK 或 runtime。

本机替代验收：Rust 真实配置进程用合成 Key 和回环代理探针，保存、重开、加模型、触发明确拒绝的探测及断开均没有外部请求；共享管理层通过可替换的凭据存储夹具验证保护 Key 新建、同接入替换与旧 ADC 隔离。实际 Rust Agent 经原生适配器向回环发流式请求，区分被拒的旧 Key 与明确替换后可用的新 Key，错误不回显上游内容，重定向不带 Key 跟随。桌面真实 renderer 的无窗口 Chromium 验证 Key、ADC 两条入口和替换/断开，保护输入及主进程回执使用合成夹具。Mac 真 TUI PTY 验证 Key 模式输入遮罩、取消及选模型，未写真实系统 Keychain。实际 Console Key、云项目权限及 Windows 仍待实机验收。

## 随版模型与维护

借鉴 OpenCode [配置与目录分层](https://github.com/anomalyco/opencode/blob/v2.4.5/services/site/src/docs/content/providers.mdx)：目录描述候选，调用仍由自己的 provider adapter 和对应认证负责。CBA 不复制 OpenCode 或 Models.dev 的目录内容；只采用官方文档中的原生 Google 文本与函数调用模型。合作伙伴协议、Live、生成图片/音频、Embedding、已知受限验证客户型号不作为普通接入的初始候选。

随版本库 `src/model_catalog/google_reference.rs` 数据核对日：**2026-12-05**。每条接入路由的三款均为原生 GenerateContent 文本＋函数调用，Developer 分别使用 Developer Key、Vertex 使用标准项目服务账号授权 Key 或 ADC，固定路由互不混用。选用明确配置的实例，不推断项目实际授权或消费类别。

| 型号 | 选择取舍 | Developer 来源 | Vertex 来源 |
| --- | --- | --- | --- |
| `gemini-3.8-flash` | 较新 Flash，长程编程与多步任务 | [AI Studio](https://aistudio.google.com/docs/models/gemini-3.8-flash) | [Google Cloud](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-8-flash) |
| `gemini-3.6-flash` | 前代通用 Flash，适合开发迭代 | [AI Studio](https://aistudio.google.com/docs/models/gemini-3.6-flash) | 不预置：[新/非活跃项目已不能使用](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-6-flash) |
| `gemini-3.5-flash` | Vertex 的另一款通用 Flash | 不预置：[Developer 已改为转发到 3.6](https://aistudio.google.com/docs/models/gemini-3.5-flash) | [Google Cloud](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash) |
| `gemini-3.5-flash-lite` | 低延迟、轻量与成本优先 | [AI Studio](https://aistudio.google.com/docs/models/gemini-3.5-flash-lite) | [Google Cloud](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash-lite) |

维护时同时核对 AI Studio 模型页、[Vertex 生命周期](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/model-versions)、各模型支持位置/协议/鉴权，更新表项和日期，并跑三路快照、选择和原生请求测试。Vertex API Key 用全球 publisher 路径；ADC 只派生官方列出该位置的条目，不偷偷改位置或从 ADC 改用 Key。`us`/`eu` 使用 Google 指定的 [多区域主机](https://docs.cloud.google.com/gemini-enterprise-agent-platform/resources/locations#multi-region-endpoints)，与单区域、global 不同。手工 ID 不受该表限制。这些参考的 65,536 是官方输出上限；每轮初始 8,192 是 CBA 本地输出预算，非服务限额。新增或更新引用不重写现有手工 profile。移除不再推荐的未修改参考时，不替用户切到另一模型。Express 权益不是此标准项目 Key 模式承诺。

## 来源与验证边界

[Developer GenerateContent](https://aistudio.google.com/api-reference/generate-content) · [函数调用与签名](https://aistudio.google.com/docs/function-calling?generate-content=true) · [显式模型目录](https://aistudio.google.com/api-reference/models) · [Vertex 原生请求](https://docs.cloud.google.com/gemini-enterprise-agent-platform/reference/rest/v1/projects.locations.publishers.models/streamGenerateContent) · [标准 ADC](https://docs.cloud.google.com/docs/authentication/application-default-credentials)

Developer 阶段技术检查：真实 Agent＋本机 SSE 启动普通任务，接受签名 Call 后确实只执行一次，到第二请求按原 ID 带回工具结果；另核并行同名工具关联、取消中间流、307 不转发、真实失败结构归类、跨源不回放原生签名及 JSONL 冷重开。Rust 桌面配置进程验证独立接入新增、显式模型选择、无保存探测、保护协议/端点及精确断开。

Vertex 阶段技术检查：受控 ADC 子进程覆盖标准目录/进程环境/源更换与结构化失败；官方 SDK 向合成 OAuth 服务实发 refresh grant，原生发送器回读两次真实 SSE，第二次使用续期令牌。两次按指定资源项目和区域的路由发出，独立配额项目走 header，未发送 Developer Key。真实 Task 测试覆盖成功、失败、停止与丢弃 future 时关闭采样作用域；合成 SDK 验空闲和单次采样不剩后台续期。真实桌面配置进程验只改精确接入、旧请求不能复活已断开的接入，ADC 与其他服务、会话保持。安装许可沿既有通知集打包。

交互检查：Mac 无窗口 Chromium 核对实际桌面 renderer 的 Key/ADC 两种表单、候选与错误、项目/区域、窄窗和精确修复入口；真实 TUI PTY 验两种 `/configure` 表单，Vertex 在空合成配置中先建接入再手填模型，用 `/models` 显式选用，不写默认或发送真实请求。不把无窗口浏览器、隔离回环或真实 PTY 说成 Mac 可见桌面或 Windows 验收。

隔离测试只有明确引用的回环／合成身份，没有查真实用户凭据、开真实 Google 服务、测试项目权限/费用，或把样例数据作为可用性声明。Mac 没有开启可见验证窗；Windows、真实厂商账号及供应商服务需要另验。
