# 服务凭据与本地配置清理｜桌面复验

入口：设置 → 模型与接入 → 服务。这里管理接入和保存的本地配置，不是工作模型下拉、历史记录或系统凭据库。

- 原分歧：桌面投影的 `connected` 对普通认证绑定只说明配置存在，`credentialStatus` 才能区分本机已知缺项。旧服务页只用前者分组，继承了「有配置＝已连接」误读。对照 [OpenCode V2 的账号、环境与管理边界](https://opencode.ai/docs/cli/providers/) 与 [使用策略](https://opencode.ai/docs/policies/#providers)：清理对象、配置存在和可用性是分开的，CBA 不引入其 SQLite、provider policy 或 V1 的停用配置。
- 可用组表达本机进入条件，不保证网络或厂商接受：合法的无 Key Custom、进程检测到的非空环境变量（标未验证远端）、就绪账号。确知缺 env 或已断的已保存 SDK 进「需要处理」；不会将保护引用的存在当作 Keychain/Credential Manager 实际有 Key。是否存在、能否读取由正常的显式接入/请求渠道确认，设置渲染不读保护 Key、不代理授权、不发探针。
- 已保存 SDK 先明确断开认证绑定，随后才有「移除本地配置」，确认明示准确服务、关联模型数、默认和历史影响。复用当前配置版本锁和共享模型事务，删除指定服务及关联 profiles/命中默认，再清该服务的目录缓存与工作偏好。部分清理失败如实显示。正常 Custom（含明确免认证）不走这个入口；原明确移除仍保留。目录只提供连接入口。无自动遍历、无 Key 或环境变量删除、不写对话、不停止在途轮。
- 旧 SIWC 当前仍在原账号流程中重连/断开。本机存储缺记录也可能投影为已断，在途登录与不同平台状态不能仅靠这个显示证明本地引用安全可清；不新增 SIWC 删除或远端撤销操作。

## 验证

- 红测：隔离真 Electron + 基线 Rust 在「需要处理」里找不到缺 env；服务仍按旧绑定分组。当前 `desktop/test/e2e/service-credential-management-check.mjs` 通过全部三组：已知缺 env、有 env、免密 Custom、保护引用待验、Mac 不支持账号和纯目录各按事实展示；打开已断接入的重连表单；真实二次确认的取消、确认期间外部改绑定/默认、重新明确断开后成功清理（含隐藏模型、清空命中默认、其他服务及逐字节历史保留，目录再出现）；现有 Custom 移除仍通过。
- `cargo test --test desktop_data forget` 2 项，覆盖还绑定环境凭据、非 SDK、未知 ID、旧版本拒绝；另在隔离目录把精确缓存位置变成目录，确认仅相关配置已提交、缓存失败回执明确。既有 Rust 服务生命周期 6 项、主进程/选择器 14 项通过；`desktop-model-picker-disconnected-check.mjs` 在同版本 Electron/Rust 通过 11 个断开、历史、错误和选择器断言。
- 使用同源 Rust/真 Mac Electron、独立用户目录与受控回环模型。没访问用户 Keychain、真实服务或用户历史。Windows 原生凭据、真实 SIWC/DPAPI 未实测，Mac 只验证不支持的真实状态和未提供删除。
