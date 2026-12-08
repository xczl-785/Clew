# Clew

面向个人本地日常开发的通用编码 Agent。核心 Agent Harness 与本地 `app-server` 控制面使用 Rust 实现，**Clew TUI** 与 **Clew Desktop（Electron / React）** 不分主副、分离分发，共享 `~/.clew` 下的配置、凭据、会话历史、工具执行域与权限语义。

Clew 在绑定工作区内理解代码、修改文件、在受控权限边界内执行命令并给出可审计的结果；长期只面向个人本地使用，不建设服务端或云端多租户。

---

## 核心特性

- **TUI 与 Desktop 双表现层**：各自独立安装与更新，底层共享同一套 Rust 控制面与单写者会话机制。
- **受控本地执行与沙箱**：只读仓库检索、多文件补丁编辑；命令执行遵循宿主权限与显式审批（Windows 基于内置 MXC helper，macOS 基于 Seatbelt）。
- **持久化会话与上下文治理**：JSONL 持久对话、中断恢复、上下文压缩、会话分叉（`/fork`）与运行中插话（Queue / Steer）。
- **规则、Skills 与子 Agent 协作**：支持 `~/.clew` 全局规则与项目 `AGENTS.md` 分层规则、`$skill` 扩展以及受控子 Agent 委派。
- **多模型接入**：支持 OpenAI、Anthropic、Gemini / Vertex 及自定义兼容端点，密钥与配置文件分离存储。

---

## 安装与更新

### Clew TUI（独立分发）

无需安装 Rust 环境，**重复执行即可更新到最新版本**：

Windows PowerShell（x64）：

```powershell
irm https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.ps1 | iex
```

macOS（arm64 / x64）：

```bash
curl -fsSL https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.sh | bash
```

> 默认安装位置：Windows 为 `%LOCALAPPDATA%\Clew\bin`，macOS 为 `~/.clew/bin`。也支持通过 `-Archive <zip>` / `--archive <tar.gz>` 离线安装本地压缩包。

### Clew Desktop（桌面端）

独立桌面应用构建与使用见 [desktop/README.md](desktop/README.md)。本地一键打包安装包：

- **Windows**：双击 [package-clew-desktop.cmd](package-clew-desktop.cmd)（安装包输出至 `desktop/release/`）
- **macOS**：运行 [package-clew-desktop.command](package-clew-desktop.command)（`.app` 输出至 `desktop/release/`）

---

## 快速开始（TUI）

进入任意本地代码库启动：

```powershell
cd D:\path\to\repository
clew
```

常用启动参数：

- `clew --repo <目录>`：显式指定目标代码库（从主目录或磁盘根目录启动时请使用此项）
- `clew --resume <thread-id>`：跨工作区恢复指定受管会话
- `clew config path`：查看当前用户级配置文件位置（默认 `~/.clew/config.json`，模板见 [config.example.json](config.example.json)）

首次使用在 TUI 中输入 `/configure` 配置模型接入，再输入 `/models` 选择模型与思考档位。

| 场景 | 常用操作 |
| --- | --- |
| 发送 / 插话 / 排队 | `Enter` 发送（运行中为 Steer），`Tab` 排入下一轮，`Ctrl+J` / `Shift+Enter` 换行 |
| 取消与取回输入 | `Esc` 请求取消并等待收尾；空闲时 `Ctrl+U` 取回未发送草稿 |
| 引用文件与技能 | 输入 `@` 选择工作区路径；输入 `$` 或 `/skills` 选择并管理 Skill |
| 会话与协作 | `/sessions` 搜索/改名/删除会话，`/new` 新建，`/fork` 分叉，`/agents` 查看子 Agent |
| 权限与审批 | `/permissions` 调整当前会话权限级别 |
| 退出 | 空闲时 `Ctrl+Q` 或 `Ctrl+C`（未完成回合下次按中断恢复） |

---

## 从源码开发与打包

机器需具备 Rust / Cargo 及本机编译工具（Windows 需要 MSVC C++ Build Tools）；构建 Desktop 另需 Node.js 22.18+。

### 构建并安装（日常开发主入口）

日常修改源码后快速编译并更新本机开发版 `clew`（Windows 会自动按正确顺序先后构建 `clew` 与 `mxc-helper`）：

```powershell
# Windows PowerShell（默认 debug，加 -Release 构建优化版，-SkipBuild 仅重装已有产物）
.\scripts\dev-install.ps1

# macOS / Linux
bash scripts/dev-install.sh
```

从源码直接运行（不安装）：`cargo clew <repository-path>`。

### 本地打包独立 TUI 压缩包

产出脱离源码与 Rust 环境的自包含压缩包与 `.sha256`（输出至 `dist/`）：

- **Windows**：双击 [package-clew-tui.cmd](package-clew-tui.cmd) 或运行 `powershell -File scripts/package-tui.ps1 -AlsoLatestAlias`
- **macOS**：运行 [package-clew-tui.command](package-clew-tui.command) 或 `bash scripts/package-tui.sh --also-latest-alias`

### 常用检查与维护

```powershell
# Rust 离线确定性测试与全目标检查
cargo test
cargo check --locked -p clew --all-targets

# Desktop 类型检查与核心壳测试
cd desktop
npm run typecheck
npm run test:shell
```

清理 `target/` 编译缓存可使用根目录的 [clean-cache.cmd](clean-cache.cmd)（Windows）或 [clean-cache.command](clean-cache.command)（macOS）。

---

## 仓库结构

```text
Clew/
├─ src/                         # Rust 核心 Harness、app-server 控制面、CLI 与 TUI
├─ crates/
│  ├─ coding-patch/             # 多文件补丁引擎与 Turn 差异算法
│  ├─ responses-protocol/       # Responses 流协议校验库
│  ├─ restricted-execution-mxc/ # Windows MXC 沙箱执行与 helper
│  └─ restricted-execution-seatbelt/ # macOS Seatbelt 沙箱执行
├─ desktop/                     # Electron / React 桌面端表现层
├─ scripts/                     # TUI 安装/更新、本地打包、开发安装与维护脚本
├─ locales/                     # 界面国际化资源
├─ tests/                       # 确定性集成测试与微型代码库夹具
├─ docs/                        # 定位、状态、行为契约、架构与使用指南
├─ AGENTS.md                    # Agent 协作规则与文档路由
└─ WORKFLOW.md                  # 协作、评审与切片工作流
```

---

## 文档导航

| 主题 | 文档入口 |
| --- | --- |
| 当前主线状态与待验事项 | [docs/STATUS.md](docs/STATUS.md) |
| 项目定位与非目标 | [docs/MISSION.md](docs/MISSION.md) |
| 行为契约总入口 | [docs/contracts/BEHAVIOR_CONTRACT.md](docs/contracts/BEHAVIOR_CONTRACT.md) |
| 系统架构与模块边界 | [docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md) |
| 已实现能力与回归入口 | [docs/capabilities/README.md](docs/capabilities/README.md) |
| 桌面端构建与使用说明 | [desktop/README.md](desktop/README.md) |
| 日志排障与本地数据维护 | [docs/guides/LOGGING.md](docs/guides/LOGGING.md) · [docs/guides/local-data.md](docs/guides/local-data.md) |
| 文档全目录与延期登记 | [docs/README.md](docs/README.md) · [docs/DEFERRED.md](docs/DEFERRED.md) |
| 历史实现与归档回溯 | [docs/archive/README.md](docs/archive/README.md) |
