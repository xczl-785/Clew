# 编码 Agent 网络能力：需求与外部实现调查

调查日期：2026-11-05。本文封存固定版本调查证据和当时的候选适配判断，不是当前开工指令。当前动作只见 [STATUS](../../STATUS.md)，专题验收见[收口记录](../closed/2026-11-05-web-retrieval.md)。

## 需求焦点

用户已选择先做网络，要求优先了解和复用成熟实现；分别委派两个 subagent 调查本地 Codex 与线上 OpenCode，并使用 external-exploration。随后用户指出受管代理与网页抓取/搜索不同层，要求用 problem-framing 收敛当前要提供的服务。

用户已确认本轮目标：编码任务中能搜索公开成熟方案，读取官方文档和源码，核实原文并给出来源；同时支持直接读取用户提供的公开链接。尚未选择具体工具实现或供应商。用户随后新增本地 `D:\Program\deepseek-harness`，要求优先调查其实现，与 Codex/OpenCode 找共同结构和可复用的库或成熟开源方案。

范围包括公开资料搜索、指定 URL 正文读取、长内容继续读取/定位、来源引用，以及超时、限额、访问失败、正文不完整等必要反馈。优先覆盖公开技术文档、普通静态网页和 GitHub 公开文件/README。不新增登录态/私有站点访问、浏览器操作、非网页文本解析、网络治理、通用 MCP 管理平台、多服务自动切换或自建爬虫。现成服务附带的动态页面能力可以使用，但不承诺普遍支持。

需要分别判断：

| 能力 | 典型场景 | 当前处置 |
| --- | --- | --- |
| 命令出网 | 下载依赖、Git、网络命令 | 已有宿主开关；用户反馈确认 TypeScript 文档/GitHub API HTTP 200 及公开仓库 git ls-remote 成功，不推广为依赖下载、私有认证或推送已验证 |
| 已知 URL 读取 | 阅读用户给出的官方文档、GitHub 文件 | 当前信息获取方案的重点 |
| 搜索及后续原文读取 | 只有问题时定位方案和一手来源 | 当前信息获取方案的重点 |
| 受管网络 | 域名限制、强制代理、联网审批 | 保留候选证据；没有具体需求前不作为当前前置建设 |

本轮没有实现工具、安装组件或选定服务。Skills S22-D 没有启动。

## CBA 已有事实与本机配置操作

`src/permissions.rs` 的 `NetworkPermission` 已有 Deny/Allow，默认 Deny；`src/tools/run_command.rs` 将其映射到执行后端。Windows MXC 和 Mac Seatbelt 均有 Allow 分支。现有权限契约要求会话冻结权限，新建/重新打开时读取宿主配置，子方继承父上界。

本机默认用户配置检查时为 deny。用户明确确认 allow 包含公网、本地网络及入站访问后，已将该配置唯一的 network 字段改为 allow，并解析及回读确认；其他配置未改。机器配置与凭据不进入仓库。指定 `--config` 的入口另行使用指定文件。

命令环境为白名单，Windows 当前不传播 HTTP_PROXY/HTTPS_PROXY 等宿主变量；因此沙箱 allow 并不证明需要代理的命令已经可访问外网。主方未执行真实 CBA 联网任务；用户随后提供 CBA 实测反馈截图，确认上述三个公开目标的 HTTPS/Git 只读访问成功。反馈同时明确没有专用读取工具或搜索入口，当前命令抓取不构成稳定完整的研究闭环。

## Codex：本地源码证据

本节为第一轮摘要；聚焦补查发现当前版本还含默认关闭的独立 function `web.run` 扩展。完整接线和限制以[后续固定版本比较](2026-11-05-web-retrieval-comparison.md#codex完整接口依赖远端资源服务)为准；它同样依赖远端搜索服务，并没有可直接提取的网页后端。

只读仓库：`D:\Program\codex`，HEAD `013972416711fafcc05fee618d42d22d1a4e3c7c`，调查时工作树干净。未构建、运行或修改该仓库。以下路径相对此仓库。

### 信息获取能力

- `codex-rs/core/src/tools/hosted_spec.rs:14` 生成 hosted `ToolSpec::WebSearch`；Cached/Indexed/Live 控制声明参数。
- `core/src/tools/router.rs:202` 不把 hosted search 当成本地 function handler。
- `core/src/web_search.rs` 消费/展示服务端 Search、OpenPage、FindInPage 动作。
- `core/src/config/mod.rs:3152` 依据 provider capability 约束模式。

适配判断：这些客户端代码不能独立提供搜索与页面读取服务，不能假定所有 CBA 模型服务支持相同 hosted tool。若目标是跨模型一致的信息获取，应另选现成服务/工具接口。

### 受管代理候选

独立 `codex-rs/network-proxy` 同时提供二进制与 Rust 库，基础代理不依赖 codex-core。入口为 `network-proxy/src/main.rs:28`，可使用独立 JSON 配置。支持 HTTP/CONNECT、SOCKS、域名策略、上游代理及可选审批 hook；MITM/凭据代理不是基础联网的前提。

关键接线：`src/proxy.rs:775` 准备代理环境，`:1147` 同时准备环境与沙箱上下文；`exec-server/src/process_sandbox.rs:385` 将代理与执行生命周期结合。仅设置代理变量不会阻止直连，必须配合平台沙箱。

- Mac：`sandboxing/src/seatbelt.rs:319` 可限定允许的代理 loopback 端口。
- Windows MXC：`mxc-sandbox/src/policy.rs:229` 放行整个 127/8 和 ::1，要求 allow_local_binding=true；不能宣称域名策略限制所有本机服务。与 CBA 已有 HostLoopback 候选形态接近。
- `limited` 按 GET/HEAD/OPTIONS 控制；HTTPS 方法控制需要 MITM，不能将它直接等同无副作用联网。
- 独立二进制使用静态配置，不自带 Codex TUI 审批；审批与会话授权需要外围控制面。

组件依赖内部 utils 和固定 Rama 等依赖，不能假定拷贝一个目录即可构建。许可证 Apache-2.0，实际提取仍需核对相关 NOTICE 和依赖；未完成完整许可证审计。没有验证官方独立发布二进制可获取性。

本轮只静态核对源码与测试定义，未运行测试；现阶段不建议将完整代理体系列为获取文档/搜索能力的前置。

## OpenCode：线上官方源码与服务证据

官方仓库 `anomalyco/opencode`，固定 HEAD `1e4ad07511ac6f1161b1c589aedf00aadade1a98`，提交时间 2026-11-04T20:31:56-06:00。本次以 V2 源码为准，搜索索引仍混有 V1 内容。subagent 只读浅克隆检查，未安装依赖或运行应用/测试。

### 搜索与网页读取

- [webfetch 实现](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/tool/plugin/webfetch.ts)：HTTP/HTTPS URL 校验、首 URL 权限检查、手动重定向、默认 30 秒/上限 120 秒、最多 5 MiB、文本处理及 HTML 转换。
- 重定向逐跳 `assertNotDenied` 只阻止显式 deny，不会针对 ask 再次询问，不能把它描述为每跳完整审批。
- 未发现私网/IP/DNS 地址拦截；loopback HTTP 服务是其测试目标，故不能作为防 SSRF 网关复用。
- [搜索 provider 注册](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/plugin/websearch/index.ts)：Exa、Parallel、Firecrawl、Tavily、TinyFish，调用外部服务，并非自行构建搜索引擎。
- [MCP 搜索调用辅助](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/packages/core/src/plugin/websearch/mcp.ts)：有界 HTTP JSON-RPC/JSON/SSE，25 秒超时、256 KiB 响应上限；不要求本地启动搜索服务。

第一方现成候选：

- [Exa hosted MCP](https://exa.ai/mcp)：提供搜索、网页读取，可无 key 开始使用；部分能力或额度需认证。
- [Parallel hosted MCP](https://parallel.ai/mcp)：提供 web_search 和 web_fetch，可无账户/key 开始使用，但有限额。

以上为官方声明和接入源码证据，不是用户环境中的服务可用性、效果、费用或长期免费保证。正式接入前应核对当时条款，并实际验证目标文档、GitHub 页面及源码等任务。

### 权限与复用边界

[SECURITY.md](https://github.com/anomalyco/opencode/blob/1e4ad07511ac6f1161b1c589aedf00aadade1a98/SECURITY.md#L15-L21) 明确不提供 Agent 沙箱，权限确认是操作控制；shell 使用普通进程和宿主/会话环境。它的 URL/query/命令权限规则不能替代 CBA MXC/Seatbelt。

[网络配置](https://opencode.ai/v2/docs/network/)使用标准代理变量及 NODE_EXTRA_CA_CERTS。通用 MCP client 采用现成 Streamable HTTP transport；第三方 MCP 服务的实际网络访问由服务方承担，不受本地命令沙箱约束。

其 TypeScript/Effect 实现不适合作为 Rust 源码依赖；更合适的复用对象是外部服务协议与成熟客户端。根许可证 MIT，若复制代码仍需保留版权许可；外部服务条款独立。

## 下一步判断

优先验证能否用一个现成服务完成“搜索 → 读取原文 → 返回来源”，同时能读取用户明确给出的 URL。先判断服务覆盖、跨模型可用性、凭据/额度、错误取消和结果容量，再选择接入范围；不预先移植 OpenCode 的多 provider 平台或 Codex 审批控制面。

若本地直接读取内网、避免第三方中转或其他实际需求出现，再比较本地 HTTP fetch。受管代理仅在明确需要限制/治理命令出网时重开。正式行为和实施方案尚待对齐，本记录不授权引入依赖或部署组件。
