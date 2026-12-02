# Desktop / TUI 设置与当前会话事实对齐

本轮范围：Skills 管理、当前会话 MCP 发布目录、Windows ChatGPT 账号入口、逐模型自动预算。没有改模型选择优先级、权限、提供商凭据或子代理权限。测试仅隔离数据和回环模型，不使用真实账号或付费服务。

## 已执行

- `desktop/test/e2e/desktop-parity-settings-check.mjs`：Mac 实际 Electron + 本次正式构建/安装脚本生成的 Rust sidecar。从输入框选择精确 Skill 再清引用；启停写入隔离 config 并读回；发送一次受控模型回复后显式刷新当前会话；Mac 账号入口明确不支持；当前会话空 MCP 目录不触发模型请求。不是 Windows 原生验收。
- `desktop/src/renderer/parity-settings-check.mjs`：实际构建的 renderer、隔离桥接夹具，覆盖 Skills 配置成功但 live 接纳失败的分开反馈、活动轮排队刷新、逐模型预算、账号取消与 MCP 目录。系统浏览器和真实授权没有打开。
- `desktop/src/renderer/mcp-runtime-status-check.mjs`：会话切换、配置版本变化、迟到响应不会复用旧运行态。
- `desktop/test/chatgpt-login.test.mjs`：确认期间取消不生成进程；配置版本再核；取消后迟到成功不能更新界面；一次性本地程序验证私有 stdin EOF 及收尾。`skill-policy.test.mjs` 区分持久保存失败与会话接纳失败；`model-settings.test.mjs` 验证自动预算命令及版本边界。
- `src/desktop_extensions.rs::tests::skill_toggle_uses_exact_identity_and_rejects_stale_version`：同名不同来源只改选中身份，旧版本/错误 ID 拒绝。`app_server::server::desktop_skill_policy_tests` 验证策略与实际刷新且不采样模型。
- `model_management::tests::automatic_budget_adoption_refresh_and_reload_preserve_manual_and_frozen_values`：共享 TUI 自动预算、目录刷新/重读、手工值及冻结值边界。
- `tests/mcp_http_app_server.rs` 六项真实 stdio/HTTP 夹具通过，包括审批前零调用、非法参数、禁网/停用/未知目标、业务失败/断连不重放、取消回收和生产超时。运行/空闲目录查询另外断言直接 alias，且不产生 MCP 网络请求。

## 设置文字的三语回归

- `desktop/src/renderer/parity-settings-locale-check.mjs` 使用真实组件和隔离桥接夹具。以功能检查点 `e4d14ab` 的原组件运行时，英文入口仍显示中文，`Search models` 断言为 RED；现已覆盖英文/繁中模型、服务、账号、受保护输入和 MCP 主要弹窗及状态标签。
- 明确字典只作用于界面自有文字；服务/模型名称、模型 ID、MCP 工具名、路径及第三方诊断不做转换。语种热切时自定义服务和 MCP 未提交字段保留，不重取服务配置；1264 与 680 宽度无文档横向溢出。
- 中文原有组件用例、实际 Mac Electron + staged sidecar 用例仍通过。英文/繁中是实际 Chromium 组件测试，不冒称 Windows 原生或真实账号登录验收；共享语言存储/系统语言接入由同批 D 特性统一验收。

## 账号与工具声明边界

Windows SIWC 的浏览器启动、回调、令牌提交仍归 TUI 同一 Rust owner；Desktop 仅在可信确认后启动固定 sidecar 命令，不新增通用打开 URL/命令接口。授权 URL 不过渲染器，取消通过私有管道 EOF 交回 owner；其凭据提交继续检查取消与同一持久 generation。该 Windows 路径的真实系统浏览器、实际登录/重新授权和令牌存储未在本轮 Mac 验证，已有 Windows 专属测试不计为本轮实测。

MCP 夹具曾仍把 `mcp__...` 期待成 Custom Chat 顶层声明，已按既有 `13805ae` 的 `call_mcp_tool` + Host MCP catalog World State 校正。原始 schema/精确 alias、类型化参数、审批和落盘断言仍保留。删除发布目录可能追加 system 消息，因此后续 tool 响应按最后非 system 消息定位，不降低失败/重放断言。

## 前置基线修复

基线 `prepare_skill_input` 把 `&SessionPort` 跨 await 持有，导致既有 `tokio::spawn` 测试不满足 Send。现仅在非空且同步有效的引用上先取得 owned SkillsSession/执行域，再构造 Future；空输入和非法引用不新增目录读取。未扩大 Sync 约束或读取权限。
