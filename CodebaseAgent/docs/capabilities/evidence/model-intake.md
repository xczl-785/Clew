# 模型接入实例、精确断开与 Custom 目录

## 验证目标

SDK 类型是调用适配器，不是接入的唯一键。服务设置可以同时保存同类型、同地址、同名的多个实例；模型、凭据、缓存、当前选择都通过稳定实例、profile 和实际请求作用域关联。对照 CC Switch v4.0.47（`95d4ce7`）的接入清单、所属模型和明确选择，不引入跨应用写入、路由、代理或新的工作台布局。

## 最小复验

从 `CodebaseAgent/` 下用隔离数据执行。Rust 用动态回环端口、假凭据和临时配置，不连接真实厂商或系统密钥库。

```sh
cargo test --locked --offline --bin codebase-agent model_management::tests::
cargo test --locked --offline --bin codebase-agent tui::provider_configuration::tests::
cargo test --locked --offline --test desktop_data
npm --prefix desktop run typecheck
npm --prefix desktop run build
```

| 证据 | 验证边界 |
| --- | --- |
| `same_sdk_endpoint_and_slug_keep_catalog_sampling_and_detach_scoped_to_instance` | 真 app-server 两个新建同名 SDK 接入、同一地址、同一 slug、两份合成 Key。真实目录和模型请求分别收到预期认证并回正确结果。A 的真实请求仍在等回包时，由独立进程断开 A；历史文件在提交瞬间逐字节不变，冻结的 A 仍完成。之后显式选择 B 可正常请求其独立配置和模型；再次启动 sidecar 后精确移除结果不变。 |
| `custom_catalog_returns_candidates_without_saving_or_choosing_and_cannot_revive_deleted_service` | 先保存零模型连接，再查询真实回环目录，返回候选但不写配置或默认；明确添加后才持久模型。第二个进程在目录请求返回前断开，迟到结果不能恢复服务、模型或缓存。 |
| `model_management::tests` | SDK、Custom、账号本地绑定精确移除；账号共享授权不被撤销，配置版本与异步接纳分别核对；偏好、目录、既有配置与后续轮读取回归。 |
| `tui::provider_configuration::tests` | 无窗口 TestBackend 验证按键和绘制，包括 Custom 名只读、编辑后才保存、目录候选属于当前接入、已配置模型不覆盖、退出仅取消所属查询、Enter 进入未保存草稿且不改默认。 |

Mac Electron 和真实 sidecar，使用隔离配置：验证同 SDK 同名/地址的显示区分和按 ID 选择，暖模型菜单不重新读取本机配置，现有 SDK 编辑页可到达保护密钥输入，Custom 已有名称只读且修改地址保存不发送模型请求。保护输入可见不等于已经对真实 Keychain 做新写入。节点与界面原生确认取消/断开重写的测试路径在 `desktop/test/e2e/service-credential-management-check.mjs`；新版未整条在原生窗口执行。Windows 原生、真实服务鉴权/生成、共享 OAuth 撤销或系统密钥变更不在这次验收结论内。

无可见窗口的补充界面验证：在 `desktop/` 执行 `node test/e2e/model-intake-renderer-headless-check.mjs`（Playwright 的 Chromium headless shell；已有其他兼容版本可用 `CBA_QA_CHROMIUM_HEADLESS_SHELL` 指定）。真实设置 renderer 配替身 IPC，验证 Custom 名不是可编辑字段、有未保存地址时不发查询、取消后旧地址/焦点恢复、目录失败显示安全的 HTTP 404 说明、不透传上游正文或自动新增、不把失败当生成不可用；重试成功后从候选保存仍不改默认，断开动作只传目标 ID。它与真 sidecar 回环测试互补，不替代 Electron 的原生确认或系统凭据测试。
