# CodebaseAgent Agent Instructions

## 项目定位

本项目是一个面向任意本地代码库的编码 Agent，使用 Rust 实现，并通过实践理解和验证 Agent Harness 核心机制。目标是在用户要求和宿主权限内完成代码理解、修改、适当验证与结果交付；不再以只读代码库理解作为产品定位，也不设置独立只读或 Plan 模式。

Codex 只作为架构参考和后期大型测试目标。本项目不得成为 Codex workspace 成员、Git submodule 或源码路径依赖，也不得把 Codex 的目录、类型或 Prompt 硬编码进通用实现。

## 开始工作

没有继承上下文的 Agent：

1. 必须先读 [docs/STATUS.md](docs/STATUS.md)，确认当前阶段、唯一推荐动作和门禁状态。
2. 参与设计、实现或接替工作时，再读工作区 [WORKFLOW.md](../WORKFLOW.md)，遵守分工、对抗性审查和迭代闭环。
3. 再按任务读取下面的唯一事实来源，不要默认全文读取所有文档。

| 当前任务 | 需要读取 |
| --- | --- |
| 初次了解项目用途 | [README.md](README.md) |
| 判断目标、范围或非目标 | [docs/MISSION.md](docs/MISSION.md) |
| 实现、修改或评审可观察行为、工具、安全和测试 | 从 [行为契约总入口](docs/contracts/BEHAVIOR_CONTRACT.md)进入对应主题契约；只读任务相关文件 |
| 决定模块责任、类型归属或依赖方向 | [docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md) |
| 安排里程碑或判断实现顺序 | [docs/PRACTICE_PLAN.md](docs/PRACTICE_PLAN.md) 的相关里程碑 |
| 判断当前已经具备什么能力、入口和回归影响面 | [docs/capabilities/README.md](docs/capabilities/README.md)，再按索引读取单份能力文档 |
| 评估延期主题或判断能否重开 | [docs/DEFERRED.md](docs/DEFERRED.md)，再按其中引用读取对应主题文档 |
| 追溯阶段结果、旧计划或验收来源 | [docs/archive/README.md](docs/archive/README.md)，再按索引读取记录；不得用归档判断当前状态 |
| 设计或检查测试代码库 | [tests/fixtures/repositories/README.md](tests/fixtures/repositories/README.md) |
| 与 Codex 对照或判断两个工程的关系 | [docs/CODEX_RELATIONSHIP.md](docs/CODEX_RELATIONSHIP.md) |

[docs/README.md](docs/README.md) 只提供文档职责索引，不是另一条强制阅读链。

## 不可越过的边界

- 仓库读取工具保持只读边界；命令在宿主有效权限及具体批准范围内执行，遵守[权限执行契约](docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，不得绕过准入、自动扩权或因沙箱失败静默普通执行；显式Full Access仍受统一执行监管。
- 仓库访问、工具输出、Call/Output 因果关系和证据要求以 `BEHAVIOR_CONTRACT.md` 路由的主题契约为准，不能用实现便利弱化。
- 当前允许做什么、何时可以进入代码里程碑，只以 `STATUS.md` 为准；延期主题的重开条件见 `DEFERRED.md`。
- 只推进已确认范围，不批量生成无当前需求的实现骨架，不引入另一套高层 Agent 编排框架替代本工程控制面。
- 沿用现有模型接入、TUI 和执行架构；CI、发布、Docker、插件或服务端结构按明确需求安排，不为“看起来完整”提前建设。
- 不提交 API key、token、`.env` 或机器相关的绝对路径配置。

## 工作与验证方式

- CodebaseAgent 的修改完成并通过必要验证后，直接提交并推送到当前交付分支，无需逐次确认。有明确的暂缓或交付范围要求时按当次指示执行。
- 日常开发交付构建使用 README 的[构建并安装主入口](README.md#构建并安装日常开发主入口)：Windows 为 `scripts/dev-install.ps1`，Unix 为 `bash scripts/dev-install.sh`。成功构建后自动更新本机程序；普通 Cargo 测试、检查不安装。仅验证或需要隔离安装时使用独立安装根及相应 PATH 选项，避免把验证产物当成日常版本。
- 先固定一个具体场景、预期事件序列和失败结果，再定义最小接口和实现。
- 关键控制面可以借助 AI 编写，但生命周期、状态所有权、路径安全、Call/Output 顺序、循环终止和测试含义必须能由学习者解释和确认。
- Cargo 工程建立后，行为修改应先运行相关最小测试，并执行 `cargo fmt`；真实模型调用不能作为核心行为的唯一证据。
- 修改 Rust 公共类型（特别是 app-server wire）、桌面共享契约或相关 Cargo 构建配置时，在受影响端门禁补编译检查：本目录 `cargo check --locked -p codebase-agent --all-targets`，`desktop` 下 `npm run typecheck`。日常 sidecar 构建只编二进制，不能替代独立 Rust 测试/示例的编译；只改内部不触及这些契约时仍按必要范围验。改变 wire 行为还要复跑对应真实 stdio/桌面夹具。
- 纯文档和 fixture 内容变更只做静态检查，不为此额外运行 Cargo；行为代码变更按上一条执行相关测试和格式化。

## 文档维护

- 稳定目标写入 `MISSION.md`，可测试语义按主题写入 `BEHAVIOR_CONTRACT.md` 路由的唯一契约文件，模块责任写入 `ARCHITECTURE.md`，实施顺序写入 `PRACTICE_PLAN.md`。
- 当前已实现、可从入口验证的能力及其影响面写入 `docs/capabilities/`；能力文档不取代行为契约、架构或当前状态。
- 当前阶段、当前动作和门禁只写入 `STATUS.md`；延期主题及重新启动条件写入 `docs/DEFERRED.md`。
- 不在 `AGENTS.md`、README 和稳定文档中复制当前状态；使用链接指向唯一事实来源。
- 只有出现多个需要长期追踪的已接受决定时才建立 ADR 目录。

## 外部仓库

- Codex 或其他仓库只可作为只读学习或测试目标。
- 不复制大段外部实现来代替行为设计；确需复制第三方代码或资产时，先核对许可证、NOTICE 和来源标注。
