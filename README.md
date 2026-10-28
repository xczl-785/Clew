# AgentLab

用于学习和验证 Agent 相关机制的实验工程集合。各工程并列组织，独立维护目标、代码、依赖、文档和运行配置；单次工作默认只选择并启动一个工程。

## 工程索引

| 工程 | 用途 | 工作入口 |
| --- | --- | --- |
| [CodebaseAgent](CodebaseAgent/README.md) | 学习和验证 Agent Harness 核心机制，实现可绑定本地代码库的只读代码理解 Agent | [Agent 规则](CodebaseAgent/AGENTS.md) |
| [PermissionSandboxLab](PermissionSandboxLab/README.md) | 通过确定性模拟和受控真实观察，学习权限、审批、沙箱与失败恢复 | [Agent 规则](PermissionSandboxLab/AGENTS.md) |
| [RestrictedExecutionMxc](RestrictedExecutionMxc/README.md) | 独立剥离 Windows MXC 受限执行链，为 CodebaseAgent 提供执行适配模块 | [Agent 规则](RestrictedExecutionMxc/AGENTS.md) |

各工程的当前阶段和下一步由其工作入口指向的状态文档维护。

## 开始工作

日常开发以选定的子工程目录作为工作目录。让 Agent 从顶层开始工作时，明确指定工程名称；工作范围规则见 [AGENTS.md](AGENTS.md)。切换实验时，建议在对应工程目录开启新会话。

学习者与 Agent 的分工、设计审查、实现验证和接手闭环统一见 [WORKFLOW.md](WORKFLOW.md)。当前切片仍由各工程状态文档指定。

例如，从 AgentLab 目录启动 CodebaseAgent：

```powershell
cd .\CodebaseAgent
cargo run -- --repo D:\path\to\repository
```

Provider 配置、验证命令和交互方式见 [CodebaseAgent 使用说明](CodebaseAgent/README.md)。其中 `--repo` 指定程序要分析的目标代码库；实验工程的工作目录和被分析的目标目录分别选择。

## 目录组织

```text
AgentLab/
├─ .git/                 # 工作区统一版本管理
├─ .gitignore            # 跨工程通用忽略规则
├─ AGENTS.md             # 工程选择与工作范围
├─ README.md             # 工程用途与入口索引
├─ WORKFLOW.md           # 各工程共用的学习与实现流程
├─ PermissionSandboxLab/ # 权限与沙箱独立实验工程
└─ CodebaseAgent/        # 独立实验工程
   ├─ AGENTS.md
   ├─ README.md
   ├─ .gitignore         # 工程专用忽略规则
   ├─ Cargo.toml
   ├─ docs/
   ├─ src/
   └─ tests/
```

新增实验时，在顶层创建与 CodebaseAgent 并列的目录，提供工程说明、Agent 工作入口和实际需要的构建配置，再更新上面的索引。工程专用的约束、状态和学习流程留在各自目录内。

当前保留顶层 Git 仓库，各工程独立构建和启动。只有出现明确的跨工程需求时，再评估统一工具或共享代码。
