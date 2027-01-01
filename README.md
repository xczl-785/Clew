<div align="center">

<img src="desktop/assets/icon.png" alt="Clew" width="80" height="80" />

# Clew

**本地优先、模型中立、带系统级命令沙箱的编码 Agent**

Rust 核心控制面 · TUI 与 Desktop 双端独立分发 · 全部数据留在本地 `~/.clew`

[![Release](https://img.shields.io/github/v/release/xczl-785/Clew?display_name=tag&style=flat-square)](https://github.com/xczl-785/Clew/releases)
[![Core](https://img.shields.io/badge/Core-Rust%201.85%2B-000000?style=flat-square&logo=rust)](Cargo.toml)
[![Desktop](https://img.shields.io/badge/Desktop-Electron%20%2B%20React-2F3241?style=flat-square&logo=electron)](desktop/README.md)
[![Platform](https://img.shields.io/badge/Release-Windows%20%7C%20macOS-4B5563?style=flat-square)](#安装与更新)
[![License](https://img.shields.io/badge/License-Apache--2.0-2563EB?style=flat-square)](LICENSE)

**中文** · [English](README.en.md)

[安装与更新](#安装与更新) · [核心能力](#核心能力) · [快速上手](#快速上手) · [平台与边界](#平台与边界) · [从源码开发](#从源码开发)

</div>

---

[![Clew Desktop](docs/assets/clew-desktop.png)](docs/assets/clew-desktop.png)

[![Clew TUI](docs/assets/clew-tui.png)](docs/assets/clew-tui.png)

*Mac 实机截图，使用示例仓库和本地模拟模型。点击图片可查看原图。*

> **当前阶段**：`0.1.x` 早期个人日常开发版，核心机制已稳定运行，部分平台细节与发布签名仍在持续完善中。

---

## 核心能力

- **纯本地、模型中立**  
  不绑定单一模型厂商，不建云端服务。支持 OpenAI、Anthropic、Gemini / Vertex、ChatGPT 账号及自定义兼容端点；API Key 走系统凭据存储、不落明文配置，会话与配置全部保存在本机 `~/.clew`。
- **系统级命令沙箱与三档权限**  
  代码检索保持只读，修改通过多文件补丁引擎执行并保留单轮差异；Shell 命令默认运行在系统沙箱中（Windows 内置 MXC 沙箱限制工作区写入且默认禁网，macOS 使用系统 Seatbelt），配合 **每次询问 / 自动审查 / 完全访问** 三档权限与完整执行回执。
- **TUI 与 Desktop 独立分发、共享会话**  
  只用终端可单独装轻量 TUI；偏好图形界面可装 Clew Desktop（额外提供只读文件树、Git 工作树差异审阅、内置终端与可供 Agent 操作的隔离浏览器预览）。两者共用本地会话数据，同一对话可随时换端继续，不会互相写坏。
- **面向真实长任务的工作流**  
  支持 JSONL 持久历史与中断恢复、上下文自动/手动压缩、执行中途随时插话或排队下一轮、会话分叉（`/fork`）、分层 `AGENTS.md` 规则、`$skill` 扩展、MCP 客户端及受控子 Agent 协作。

---

## 安装与更新

TUI 与桌面端分离分发，按需安装其一或同时安装。

### Clew TUI（终端版）

无需安装 Rust 环境，**重复执行同一命令即可更新到最新版本**：

**Windows（PowerShell x64）**

```powershell
irm https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.ps1 | iex
```

**macOS（Apple Silicon / Intel）**

```bash
curl -fsSL https://raw.githubusercontent.com/xczl-785/Clew/master/scripts/install.sh | bash
```

- 默认安装路径：Windows 为 `%LOCALAPPDATA%\Clew\bin`（自动写入用户 PATH），macOS 为 `~/.clew/bin`（首次安装请按脚本提示加入 shell `PATH`）。
- Windows 更新前请先关闭正在运行的 `clew` 会话，避免文件占用导致替换失败。
- 如需离线安装或校验，可从 [GitHub Releases](https://github.com/xczl-785/Clew/releases) 下载对应压缩包与 `.sha256`，通过 `install.ps1 -Archive <zip>` 或 `install.sh --archive <tar.gz>` 安装。

### Clew Desktop（桌面版）

从 [GitHub Releases](https://github.com/xczl-785/Clew/releases) 下载安装包：

- **Windows (x64)**：`Clew-Desktop-Setup-<version>-windows-x64.exe`
- **macOS (arm64 / x64)**：`Clew-Desktop-<version>-macos-<arch>.zip`（解压后将 `Clew Desktop.app` 移至应用程序目录）

> 当前发布包尚未进行商业代码签名与 macOS 公证，首次安装/启动可能触发 Windows SmartScreen 或 macOS 隐私安全提示，按系统提示放行即可。桌面端详细说明见 [desktop/README.md](desktop/README.md)。

---

## 快速上手

进入任意本地代码库启动 TUI：

```bash
cd /path/to/your-repo
clew
```

首次使用只需两步：
1. 输入 `/configure` 添加模型服务（或登录 ChatGPT 账号）；
2. 输入 `/models` 选择工作模型与思考档位，即可开始对话或下达修改任务。

**常用操作速查**

| 场景 | 操作 |
| --- | --- |
| 指定目录 / 恢复会话 | `clew --repo <目录>` · `clew --resume <thread-id>` |
| 查看配置路径 / 诊断日志 | `clew config path` · `clew logs` |
| 发送 / 中途插话 / 排队 | `Enter` 发送（运行中为插话），`Tab` 排入下一轮，`Ctrl+J` / `Shift+Enter` 换行 |
| 取消与取回草稿 | `Esc` 取消当前执行；空闲时 `Ctrl+U` 取回未发送草稿 |
| 引用文件与技能 | 输入 `@` 搜索工作区路径；输入 `$` 或 `/skills` 选用与管理技能 |
| 会话、上下文与权限 | `/sessions` · `/new` · `/fork` · `/edit` · `/compact` · `/usage` · `/permissions` · `/agents` |
| 退出 | 空闲时 `Ctrl+Q` 或 `Ctrl+C`（未完成任务下次自动按中断恢复） |

---

## 平台与边界

| 平台 | 预编译发布包 | 命令沙箱后端 | 说明 |
| --- | --- | --- | --- |
| **Windows (x64)** | TUI `.zip` + Desktop 安装包 | 内置 MXC helper | 完整支持 |
| **macOS (arm64 / x64)** | TUI `.tar.gz` + Desktop `.zip` | 系统 Seatbelt | 完整支持（未公证） |
| **Linux** | 暂未提供 | 暂未实现 | 仅支持从源码构建运行 |

**设计边界**：Clew 长期定位为个人本地工具，不建设服务端/云端多租户；项目规则、Skill 与模型输出均不能绕过宿主权限与审批边界。

---

## 从源码开发

需要 **Rust 1.85+**（`edition = "2024"`）与本机 C/C++ 编译工具链（Windows 需 MSVC Build Tools）；开发桌面端另需 **Node.js 22.18+**。

### 构建并安装（日常开发主入口）

```powershell
# Windows：打包 release 归档并安装/更新本机 TUI
.\package-clew-tui.cmd

# macOS / Linux
bash scripts/package-tui.sh --also-latest-alias --install
```

macOS 也可双击根目录的 `package-clew-tui.command`。归档与 `.sha256` 保留在 `dist/`。底层脚本默认只打包：Windows 为 `scripts/package-tui.ps1`，Unix 为 `scripts/package-tui.sh`；加 `-Install` / `--install` 才安装，加 `-SkipBuild` / `--skip-build` 复用 `target/dev-install` 缓存，加 `-Debug` / `--debug` 选择 debug（默认 release）。`-StageDir <dir>` / `--stage-dir <dir>` 只将二进制与 notices 直接放入指定目录，不打包、不安装、不改 PATH；Desktop sidecar 使用此模式。

安装目标为 Windows `%LOCALAPPDATA%\Clew\bin` / Unix `~/.clew/bin`，不再写入 Cargo 的 `bin`。若旧的 `~/.cargo/bin/clew` 优先命中，需调整 PATH 或移除旧版本；Unix 安装器只打印 PATH 配置建议。Windows 替换失败时请关闭正在运行的 TUI，再用已有归档重试。隔离安装可单独调用 `scripts/install.ps1 -Archive <zip> -InstallDir <dir> -NoPathUpdate` / `bash scripts/install.sh --archive <tar.gz> --install-dir <dir>`。

```bash
# 不安装，直接从源码运行 TUI（使用 .cargo/config.toml 中定义的 workspace alias）
cargo clew /path/to/your-repo

# 启动 Clew Desktop 开发模式
cd desktop && npm ci && npm run dev
```

<details>
<summary><strong>本地打包、测试与目录结构（展开）</strong></summary>

<br/>

**本地打包独立产物**
- **TUI 打包并安装/更新本机版本**（归档输出至 `dist/`）：Windows 运行 [package-clew-tui.cmd](package-clew-tui.cmd) / macOS 运行 [package-clew-tui.command](package-clew-tui.command)。仅打包请直接调用 `scripts/package-tui.ps1` / `bash scripts/package-tui.sh`，不要传安装开关。
- **Desktop 安装包**（输出至 `desktop/release/`）：Windows 运行 [package-clew-desktop.cmd](package-clew-desktop.cmd) / macOS 运行 [package-clew-desktop.command](package-clew-desktop.command)（打包脚本未检测到代理变量时默认使用 `http://127.0.0.1:7890` 下载 Electron）

**常用验证与缓存清理**

```bash
cargo test                                    # Rust 离线确定性测试
cargo check --locked -p clew --all-targets    # Rust 全目标检查
cargo audit-test --locked -p responses-protocol # 一次性定向验收，不生成增量缓存
cargo audit-check --locked -p clew --lib        # 一次性定向检查，不生成增量缓存
cd desktop && npm run typecheck && npm run test:shell
```

日常 `cargo test/check/build` 仍启用增量；开发配置保留源码行号，依赖不生成调试信息。需要完整变量调试时临时使用 `cargo --config 'profile.dev.debug=2' --config 'profile.dev.package."*".debug=2' build`（会重编）。验收命令沿用当前工作树的 target，不能与其他活跃工作树共用；依赖下载缓存可共享。结项清理专属临时构建目录，不在编译中清理。发布打包入口和 release 配置不变。

清理 `target/` 编译缓存可运行根目录的 [clean-cache.cmd](clean-cache.cmd) 或 [clean-cache.command](clean-cache.command)。

**仓库目录**

```text
Clew/
├─ src/                              # Rust 核心执行循环、app-server 控制面、CLI 与 TUI
├─ crates/
│  ├─ coding-patch/                  # 多文件补丁引擎与差异计算
│  ├─ responses-protocol/            # Responses 流式协议校验
│  ├─ restricted-execution-mxc/      # Windows MXC 沙箱与 helper
│  └─ restricted-execution-seatbelt/ # macOS Seatbelt 沙箱
├─ desktop/                          # Clew Desktop（Electron / React）
├─ scripts/                          # 独立打包、安装/更新与开发脚本
├─ locales/                          # 简体中文 / 繁體中文 / English 本地化
├─ tests/                            # 离线确定性测试与微型代码库夹具
└─ docs/                             # 架构、契约、能力文档与排障指南
```

</details>

---

## 文档

[文档总览](docs/README.md) 按问题指向现行规则、操作指南、未决研究与历史资料。

- **项目定位与当前状态**：[docs/MISSION.md](docs/MISSION.md) · [docs/STATUS.md](docs/STATUS.md)
- **架构与行为契约**：[docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md) · [docs/contracts/BEHAVIOR_CONTRACT.md](docs/contracts/BEHAVIOR_CONTRACT.md)
- **能力索引与使用指南**：[capabilities/README.md](capabilities/README.md) · [desktop/README.md](desktop/README.md) · [配置模板](config.example.json)
- **上下文与专项验证**：[用量与前缀趋势](docs/guides/context-usage.md) · [TUI 性能](docs/guides/tui-performance.md) · [轻量编码 Eval](docs/guides/coding-eval.md)
- **排障与数据维护**：[日志指南](docs/guides/LOGGING.md) · [本地数据维护](docs/guides/local-data.md)

---

## 开源协议

本项目基于 [Apache License 2.0](LICENSE) 开源；第三方组件归属说明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
