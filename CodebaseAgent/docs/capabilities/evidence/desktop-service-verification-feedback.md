# 服务配置与验证反馈校正

## 因果与范围

- 正常 SDK/Custom 的 `protected_configured` 是本机已保存引用的只读投影，不是一次失败探测。`0d12b70` 在 GUI 新增 `unverified` 分组，`5c5f00b` 抽出分类 helper；目录查询甚至实际使用成功也不会把该引用变成另一 credentialStatus，所以原「无法验证」是持久误读，并非账号不可用。
- GUI 的 `saveModelService` 和 Custom 保存只提交配置，保存后的 renderer/main 均无暗中目录或生成请求。TUI `SaveProvider` 保存 SDK 后启动目录获取；Custom 保存不会因此运行生成探针。重开 GUI 设置为只读快照。TUI 管理视图会解析本机凭据，但不开设置即发模型生成。
- 显式模型目录是 GET `/models`（部分供应商有明确专用目录／官方参考例外）；显式 Custom「检查草稿连接」走 ProductionModel 固定小问答。两者不是同一种验证，均不应成为普通配置的常驻资格标签。
- 还发现 Desktop 桥把已有安全诊断压成 `catalog_failed`／`probe_failed`，目录原因只在鼠标 title 中。此次保留源头分类、只传白名单静态码，renderer 不渲染任意 `catalogError` 文本。未知正文含 Key 的合成响应也不能进入界面。

## 用户行为

- 普通服务在「已配置的服务」，没有「无法验证／未验证」组与徽标，不造「已验证」结论。正常组无行不显示假空态。缺 env、账号需授权、平台不支持继续在「需要处理」展示具体原因。
- 显式请求失败按本次实际事实反馈：401 核对凭据和端点；403 核对权限／资源范围，不判定 Key 无效；404 分目录与模型请求，目录不支持不等于无法调用；限流和超时提供重试。已保存模型保留。
- 目录失败说明「上次」查询，重开仍可见同版本结果，不暗示打开页面触发了新请求；成功刷新或重配后撤下。显式草稿成功仅说明本次检查通过、尚未保存。
- 不增加任何自动网络、付费探测、保存门槛、凭据探查、状态持久化或界面样式变化。多实例、断开清理与编辑入口由模型接入 feature 负责。

## 验证证据

- 测试先红：正常 protected 状态被放入 unverified；真实回环 HTTP 401 通过 Desktop 桥后只剩通用 catalog_failed。修复后定向回归通过。
- `cargo test --test desktop_data` 33 项：保存/换环境凭据/独立进程重开设置对监听端点零连接；目录成功、空列表、401/403/404/重定向保留模型，真实读超时与认证失败区分；Custom 草稿实际 POST 的成功与401/403/404/429，原始正文与秘密 canary 不出回执，不落配置或历史。
- 共享 probe 4、catalog 14、management/TUI 71 项通过，保持 TUI 的安全原因与配置生命周期。`npm run typecheck`、`npm run build` 通过。
- JS 定向 18 项：配置分类、固定错误码反馈、主进程保存不探测、模型选择资格及本机失败分类。
- headless Chromium 渲染 13 组：实际生产 React 组件+显式宿主 fixture，正常配置、原地失败、重试撤下、401/403/404/超时可读原因、未知上游文本不显示、窄窗和保存/取消/冲突路径；界面截图独立留存。renderer fixture 不冒充实际 Electron/Rust 集成。
- Mac 原生窗口因用户要求必须固定「桌面 2」而未启动，此轮没有可见 GUI 实例。Windows、原生凭据／真实账号、付费模型未实测。真实后端为隔离 Rust 子进程与回环端点，不访问用户配置、Keychain 或在运行应用。

## 外部参照

OpenCode v2.4.5 的普通 Key 保存不等于生成验证，配置／目录／实际推理错误分开呈现：[接入保存](https://github.com/anomalyco/opencode/blob/v2.4.5/packages/core/src/integration.ts#L731-L749)、[服务页](https://github.com/anomalyco/opencode/blob/v2.4.5/packages/app/src/settings/providers/providers.tsx#L487-L560)。仅对照行为，没有复制代码。
