# CBA Desktop

桌面端是本地 CBA 的另一个客户端。CLI 与桌面应用可分别使用，无需把 CLI 加入 PATH 供桌面查找。应用将与这一提交对应的 Rust 程序随包放置。没有公共监听端口，不需要单独启动服务。

## 从源码运行

从 AgentLab 根目录进入 `CodebaseAgent/desktop`。机器需有支持本工程的 Rust/Cargo、本机编译工具、Node.js 22.18+ 和 npm；可选 Git 用于查看工作区改动，“在编辑器打开”优先使用 Visual Studio Code，未安装时 macOS 用 TextEdit、Windows 用记事本（不会按文件类型执行）。首次安装依赖或编译可能需要网络。若已开发安装 CLI，无需卸载、重新配置或拷贝它。

```sh
npm ci
npm run dev
```

要生成自包含的本机未签名目录包，运行 `npm run package:dir`；产物在 `release/`。该流程是本地构建，不是签名、公证、自动更新或向系统安装。Rust sidecar 的开发/打包脚本只写本项目暂存目录，不改用户 PATH 或已安装的 CLI。Windows 采用同一工程的 MXC helper 布局。请在本机 PowerShell 中使用 `npm.cmd ci`、`npm.cmd run package:dir`，以与原生 Rust/MSVC 工具链同架构的 Node 构建。运行生成的 `release` 子目录里的 `CBA Desktop.exe`，保留整个目录，不要单独搬走 EXE。Windows 隔离复跑步骤和各平台实际覆盖范围以[验收记录](../docs/capabilities/evidence/desktop-acceptance.md#windows-本机目录包待验)为准。

## 第一次打开

1. 选择本机的项目文件夹，或打开 CLI 已有会话所在的项目。选择 Git 工作树根时可同时审阅改动；普通文件夹也可以对话。
2. 打开一个历史会话只查看记录，不会从 CLI 手中抢占它。首次发送才需要执行权。同一会话只能有一个执行者；在持有方释放后另一端可以继续，不会在正在执行时夺权。
3. 模型接入沿用 CBA 当前用户已配置的服务。没有凭据时不要把 key 写进项目文件或聊天，通过原 CBA 流程配置接入。桌面主题、草稿等属于桌面本地状态，与公共配置及历史分开。
4. 审阅面板显示整个当前 Git 工作树相对 HEAD 的变化，包括手动和其他进程的修改，不声称它们全是当前轮次生成。普通文件夹显示非 Git 状态，不妨碍对话。

[能力与范围](../docs/capabilities/desktop-local.md) · [范围与取舍](../docs/practice/cba-desktop-gui.md) · [验收与平台限制](../docs/capabilities/evidence/desktop-acceptance.md)

## 工程自检

在本目录运行以下命令。前四个不启动真实账户，也不把示例写入系统剪贴板。真实桌面 E2E 是另一个入口，使用隔离 HOME 和本机合成模型；见[独立验收的复跑命令](../docs/capabilities/evidence/desktop-acceptance.md)。

```sh
npm run typecheck
npm run test:shell
node --test test/workspace-review.test.mjs src/renderer/session.test.mjs src/renderer/conversation-find.test.mjs
node scripts/test-rich.mjs
npm run format:check
```

Rust 部分从上一级 `CodebaseAgent` 执行 `cargo test --offline --workspace -- --test-threads=1`；首次运行前须已取得 Cargo 依赖。
