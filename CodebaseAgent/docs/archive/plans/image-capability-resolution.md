# 图片能力解析：来源、责任与实现

## 问题不是 API 不能传图

代码历史：`972faff` 为 MCP 工具图片在 `sdk_stream::supports_mcp_images` 写入三个精确型号；`1184b74` 为用户附件另建同样的型号条件，桌面 `userImages` 复用该 helper；`14b731d` 的浏览器截图复用既有工具图 gate。原实现是在有限端点/型号上完成验证后选择的交付边界，不是 OpenAI 协议的普遍限制，也不是模型自行决定了授权。

旧目录只保留 text 模态证据，未把 image 声明进入真实模型快照。两个 gate 因而各自以名称代替能力，甚至 URL 大小写归一化不同。此次删除两处型号条件，不另建人工白名单。

## 外部校准（固定版本）

OpenCode 已发布 **v2.4.4 / `5b84793faccfc258d866080ae3d9bdc3586c6ae9`**：

- [schema/model.ts](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/schema/src/model.ts#L94)：未知模型的 fallback 默认 text/image 输入、tools 支持。这是它的产品选择，CBA 不采用未知即支持。
- [core/models-dev.ts](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/core/src/models-dev.ts#L715)：从模型目录映射真实 input modalities；[路由兼容声明](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/core/src/models-dev.ts#L421)另行处理。
- [session/model-request.ts](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/core/src/session/model-request.ts#L148)：按 catalog input 判别附件；L218–222、L344 将不支持的媒体替换成说明文本后继续。CBA 继续保草稿、明确拒绝，不复制静默文字降级。
- [model-compatibility.ts](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/schema/src/model-compatibility.ts) 的 `mediaInput` 是 `assets/state/root` 的 DecisionModel 媒体放置方式；[model-resolver.ts L365](https://github.com/anomalyco/opencode/blob/5b84793faccfc258d866080ae3d9bdc3586c6ae9/packages/core/src/model-resolver.ts#L365) 仅对该 runtime 使用。它不是所有提供商“支持图片”的通用开关。

对照 dev `793fe4fd055ba94834be98f276d6cc2d8810a6f6`，上述模态判断及不支持媒体处理相同，route/api API 名称/导入及 hook baseURL 等发生变化，不把 dev 专属实现冒充发布版。当前 [attachments](https://opencode.ai/docs/attachments/) / [models](https://opencode.ai/docs/models/) 是 V2 文档，不与旧 V1 Desktop 设置行为混用。

[OpenAI Models list](https://developers.openai.com/api/reference/resources/models/methods/list) 没有正式 modalities 字段，不能从现有标准 `/models` 自动获得视觉能力。[Responses create](https://developers.openai.com/api/reference/resources/responses/methods/create) 的用户 content 与 `function_call_output.output` 可含 `input_image`，只证明具体传输角色，不证明所有型号/账号。模型目录依赖选择为已批准的离线 models.dev 的 OpenAI API 服务相关字段切片，详见[可重现来源](../../../third_party/models-dev/README.md)。

## 本地职责与边界

1. 目录解析保存有界 PNG/JPEG 声明。无字段与明确否定/无效值不同，不再丢失 image 事实。只读取原有最后成功的持久目录，作用域包含配置来源、服务 ID、backend、endpoint、认证方式及凭据摘要；不加请求、登录刷新或后台探针。过期/刷新失败不冒称刚联网，跨目标/凭据不借用缓存。
2. `ImageCapabilities` 解析同一模型事实和实际 SDK/协议/route。固定快照含完整正/负/未知条目，不靠名字前缀推测；仅 chat + tools + text output + 正式 Responses route 才进入角色验证。目录只有输入模态时，不能独立开放快照没有的新 ID。自定义和 SIWC 仍不支持，别的 shard 不可跨接。
3. 未准备的 UI 候选只投 `userImagesPending`，表示静态目录/官方载体允许保留草稿并尝试本机准备，不读取凭据、不表示可向模型发送。openSession 保持 lazy；既有 start_images 在本地读取暂存并准备后，第二次真实 SessionPort 检查支持才 accepted，不新增 prepare RPC。`ModelSnapshot` 与真实 transport 用原有一次 auth 共同冻结能力。已准备工作模型、预检、工具目录、序列化和估算投影同一事实；用户是原用户 content，工具是原 CallId 的 output，不能互相换角色。PNG-only 证据可支持工具图但不能声称用户 PNG/JPEG 两种都支持。
4. 轮间 prepare 才更新模型事实。Start 后、记录输入前还有实际模型复检，配置临界变化的失败不会记录或发送图片，既有未记录草稿恢复保留。截图目录从已经 prepared 的 TurnModelState 读取，不沿用 Start 前的旧 bool，也不在轮内刷新目录。Guest 来源/可见性/权限完全保留 V3。

旧支持的三个型号在本快照仍为正，不需要新增配置。快照未知型号仍明确拒绝；发布更新才能扩充目录。真实远端授权和模型识图效果未由合成测试证明。

## 验证记录

初始新增 `gpt-4.1` 能力断言在旧三型号实现上失败，随后解析器/SDK 改为绿。核心图片套件 58 项（用户、MCP、真实回环 wire、预算、重定向、压缩/持久历史），DesktopDisplay 7 项，目录 14 项、轮间准备 2 项、actor/stdio 24 项均通过。新增 scope 测试覆盖同服务/来源/凭据匹配、错误目标不借用、旧缓存无字段回退、旧 snapshot 冻结及一次既有 auth 读取。日常 metadata projection 本身没有凭据入口。

实际 actor 验证区分：Pending 后正常准备仍不支持则在 accepted 前返回原 `model_images_unsupported`；已准备正向在轮前变负向，则 typed `UnsupportedUserImages` 映射为“本地不支持，本次未发，草稿保留”，未记录输入/未采样，不叫远端服务拒绝。已有负向 SessionPort 会在前置检查拒绝，不能靠模型猜测变成正向；明确重选或正常后续轮准备得到正向新 snapshot 后可用。不宣称未执行的热更新路径已验。

Mac Electron 用户图和历史完整合成场景在旧三款之外的 `gpt-4.1` 配置走同一生产 Responses 编码；原生 Guest 截图在原 `function_call_output` 收到真实有界 PNG。受控模型断言不是模型真实理解：解码截图与目标 Guest bounds 比例一致，中央为目标红色面，不是工作台；色彩管理会改变 CSS RGB 精确字节，未改产品去迎合夹具。前台信号采用隔离窗的 `isFocused` 替身，不等于真实 OS 焦点实测。截图角色不伪造为用户图，也没有把图放进持久日志。

隔离 Unix installer fixture通过，检查 MIT 原文和 provenance 随 CLI/sidecar 安装；Desktop dist notice 有 MIT。Windows installer fixture补齐相同来源/比对，但本机无 PowerShell，未执行 Windows 原生安装、截图/剪贴板/IME；真实供应商请求和图片识别质量亦未验。

整合主线 `5c5f00b` 后复验：模型管理 71、actor/STDIO 24、desktop-data 30、桌面 shell 55 项通过；typecheck、Desktop 构建、匹配生产 sidecar、离线快照重现及原生无网络生产入口通过。服务管理真实 Mac 回归 3 段通过，保留断开/忘记事务和历史；匹配整合 Rust 的图片/历史/真实 Guest 工具图完整 15 段再次通过。仅 scratch 源码副本将 SDK HTTP 目标替换为回环，守卫拒绝非该夹具；未给生产程序增加测试网络开关。

“无效目录”分层：目录中的显式 `input_modalities` 无效/null/空/纯文本是已观察否定，不被发布快照盖过；目录缓存整体损坏、不可读或 scope 不匹配时没有可信实际声明，依原缓存语义忽略，退回已审核发布事实，不解释为新联网成功，也不开放发布快照未知的模型。
