# Current Status

本文记录 CodebaseAgent 当前主线状态、活跃专项和开放的实机确认事项。行为规则见[契约总入口](contracts/BEHAVIOR_CONTRACT.md)，已实现能力见[能力索引](capabilities/README.md)，历史实现回溯见[归档索引](archive/README.md)。

## Current

| 字段 | 当前值 |
| --- | --- |
| 主线 | `master` 是主线。Desktop 与 TUI 同为本地 Rust `app-server` 的表现层，共享配置、历史、凭据与权限语义。 |
| 交付约束 | 桌面独立安装，使用同源 Rust；不同会话可并行，同一 Thread 保持单写者；不因验证重启用户现有应用。[桌面契约](contracts/DESKTOP_CONTRACT.md) |
| 验证边界 | 自动化测试（单测、回环 wire、夹具、DOM/PTY）与真实模型 / Windows 实机体验分别记账，不互相替代。 |
| 文档治理（当前分支） | `docs/cba-governance`：确立“个人本地编码 Agent、Desktop/TUI 双表现层”新定位，清理过期历史过程物与截图，精简 `DEFERRED` 与 `practice/`，保留可回溯的关键实现归档。 |

## 近期已合主、待实机体验确认

| 主题 | 状态与待确认项 |
| --- | --- |
| 统一思考能力层与 Vertex/Gemini `thinkingConfig` | 已合主（`829e3b7` / `d5b4ac5`）：引入 `models.dev` v2 离线快照 + 24h `ETag` 无密钥后台刷新，替换源码型号白名单；补齐 Gemini/Vertex `thinkingLevel` 与裁剪后的 `thinkingBudget`；移除模型管理页多余的「思考选项」副标题。Rust 153 项单测与桌面 typecheck/shell 通过；待重新打包后实机验证 Vertex 真实调用与思考档位切换。 |
| 模型目录统一与 Vertex 接入 | 已合主：桌面服务接入/编辑改为模态弹窗，Desktop/TUI 统一保存后自动刷新与 24h TTL 静默刷新；Vertex ADC 解除静态白名单截断，Vertex API Key 走 `models.dev` 动态目录。待真实 Google Cloud ADC 与 Windows GUI 实机交互复验。 |
| 右侧工作区呈现（V1/V2/V3 + 本机 HTML） | 已合主：标签闭环、外部只读文件预览、本机 HTML 展示、浏览器刷新/截图/Stop 与窄窗自动收起。Mac 隔离实测通过；Windows 实机待验。 |
| 工具执行生命周期与后台命令 | 已合主：后台命令显式等终态、按命令 ID 回看输出（07b）、工作区外显式 `cwd`（07a）、父子执行席位分离与恢复、补丁回执精简。自动化回归通过；Windows 原生与真实模型自主选择待验。 |
| 会话编辑、分叉、插话与图片附件 | 已合主：行内编辑最后输入、正式会话分叉（GUI + `/fork`）、待发消息转插话、桌面图片附件/历史查看、源码跳行与小窗口续接。Mac 自动化与回环已验；Windows 实机待集中试用。 |
| 请求前缀完整性与上下文压缩保真 | 已合主：项目规则新轮生效、压缩保留窗口与原用户/工具来源归属、压缩用量独立计量。Mac 回归通过；Windows 与真实服务缓存指标待验。 |
| Windows 安装包构建 | 根脚本 `package-codebaseagent.cmd` 已通过 Windows x64 构建验证（NSIS 安装包生成、`cargo check --all-targets`、桌面 typecheck 通过）；新包安装向导与实机 GUI 待验。 |

## 延期与历史入口

- [DEFERRED.md](DEFERRED.md)：所有延期主题、理由与重启条件（唯一延期登记表）。
- [archive/README.md](archive/README.md)：保留用于回溯实现决策与收口边界的历史记录。
