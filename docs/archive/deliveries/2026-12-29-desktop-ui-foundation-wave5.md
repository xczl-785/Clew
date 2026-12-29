# Desktop UI 地基迁移 · Wave 5

默认设置路由、规则编辑、模型管理及归档通过隔离真实路径测试。统一公共 Dialog/Icon/审批 Disclosure，保留业务配置、版本冲突与原生保护凭据的边界。继续 Wave 6，暂不合 master/替换应用。

## 清零

整文件删除 settings-pane.css、dialogs-polish.css、model-management.css、global-rules-settings.css、markdown-rules-editor.css、protected-key-field.css。旧 CSS **10→4**，旧护栏发生项 **203→119**，数据 SVG 精确例外1。MCP/扩展旧CSS中依赖删除设置CSS的颜色引用直接改成既有语义 Token，未新增兼容变量或业务CSS。

设置行/卡片、全局规则 Markdown、模型连接、服务/模型编辑、保护凭据、共享弹窗使用统一标准件与 Lucide。保留设置分类、当前语言、默认路径、草稿、已登记项目、归档、本机凭据边界。原生保护凭据在 Radix Select 门户覆盖期间回撤视图；恢复焦点时重新检查位置。同步外部版本引发的 Radix 隐藏表单消息不算真实编辑，修复误清冲突提示。屏宽恰好680px 使用与既有行为相同的含等号断点，Windows caption 拖动带同时避让 body 内模态门户。

## 实测

Mac Apple Silicon，真实 Chrome/Electron、当前 Rust，均采用隔离 HOME/profile/Git、合成凭据与 loopback，不读取日常账号。
- typecheck、preview:typecheck、build、preview:build、check:ui-boundaries、shell213/213、renderer62/62、preview11/11、Windows模拟DOM geometry、真实App分栏缩放均通过。
- 默认设置 general→models、键盘导航、深浅主题、inert/回焦、草稿与review保持、680px窄布局、权限CAS取消、模型可见版本、发送/排队/切语言/背景通知/上下文及字号、路径/快捷键通过。
- 真实 native 归档7组：取消与确认永久删除、跨项目标题分页与搜索、筛选迟结果、恢复原ID/收藏、窄屏回焦、不可用项目隔离。
- 真实全局规则路由：默认预览、原文精确保留、格式工具栏/撤销、保存失败、版本冲突、规则来源切换、超限阻止、取消恢复；5截图。
- 模型5套真实Chrome专属夹具（金丝雀配置冲突、各协议、Vertex、Custom、模型选择、保护凭据overlay焦点），13/13凭据主机回归；真实 Electron/Rust 3套模型测试（凭据解除3组、explicit startup2组、custom1组）全过。
- native experience5组：本地用量命令与真实持久SSE、实际审批仅呈现当前请求范围并实际执行、冷启用量、查找隔离、流式阅读位置。完整Chrome 27场景增量回归已过。
- parity settings 与 English/繁中/简中当前真实模型/MCP 路由、账号取消、技能选择/清除、exact toggle、live refresh/adoption failure、预算与真实运行工具名/ready 均通过。
- 旧测试修订仅对齐迁移前已经改变的模型编辑/自动+手动目录刷新不需确认、当前用量文案、设置默认通用与实际路由，并适配 Radix 操作；仍验证真实配置/IPC、未授权/未提交/异步结果与失败分支不变。

实际截图检查：全局规则预览/源文、归档设置及窄屏、Vertex 表单、对话及review几何。Windows原生、实际账号登录/真实Keychain、生产签名包、实体输入法和主人体验未验。最终统一两遍独审须在 Wave6 完成后。
