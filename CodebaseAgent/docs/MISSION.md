# Mission

## 定位与目标

构建一个面向任意本地代码库、长期用于**个人本地日常开发**的通用编码 Agent（CodebaseAgent / CBA）。

以 Rust 实现核心 Agent Harness，在用户授权和宿主权限边界内完成代码理解、聚焦修改、适当验证与结果交付；**TUI 与 Desktop（Electron/React）不分主副，共同作为本地 Rust `app-server` 控制面的表现层**，共享同一套配置、凭据、会话历史、工具执行域与权限语义。

## 核心坚持

- **工作区无关**：可绑定任意本地代码库，不写死特定语言、框架或目录结构。
- **核心控制面自持**：Thread / Session / Turn / Step 主循环、History 事实、Call/Output 因果闭环、权限审批、命令沙箱、取消/重试与持久恢复全部由本地 Rust Harness 拥有并经确定性测试验证；不引入黑盒高层 Agent 编排框架替代控制面。
- **双端同源**：Desktop 与 TUI 均只承担展示与交互，不成为第二套状态所有者；不同会话可并行，同一 Thread 保持单写者。
- **开放多厂商模型接入**：支持 OpenAI Responses、Chat Completions（含主流推理方言）、Google Gemini / Vertex AI 原生 GenerateContent、ChatGPT SIWC、OpenCode Go 及自定义服务；能力元数据与协议级 Lowering 分层，跨协议历史投影保持真实、不伪造签名或推理状态。
- **权限与安全边界**：仓库读取工具保持只读；编辑与命令执行遵守[权限执行契约](contracts/PERMISSION_EXECUTION_CONTRACT.md)与[编辑契约](contracts/EDITING_CONTRACT.md)，禁止绕过准入或静默扩权；显式 Full Access 仍受统一监督、取消与回收。
- **双轨验证**：核心行为先由离线确定性测试（模型替身 / 回环 wire / 夹具）证明，再结合真实模型与本机实机体验收敛；如实区分已验证、未验证与未完成事项。
- **外部参考边界**：可参考 Codex、OpenCode 等优秀实现的设计边界，但本工程保持完全独立（不作为他人 workspace 成员、submodule 或源码依赖）；确需复用第三方代码或资产时严格核对许可证、NOTICE 与来源标注。

## 明确非目标（Out of Scope）

- **服务端 / 云端多租户 / 远程执行平台**：CBA 长期只面向个人本地使用（多用户、云端编排或服务端协同由独立工程承担，不在 CBA 内建设）。
- **独立只读产品模式或 Plan 状态机**：用户要求先分析或暂不修改属于当前任务范围，不为此引入额外模式状态机。
- **重型外部索引硬依赖**：不把 Git、CodeGraph、LSP、AST 索引或向量数据库作为运行前置。
- **插件市场与通用分发平台**：不提前建设超出个人本地使用所需的插件生态或云端服务。
