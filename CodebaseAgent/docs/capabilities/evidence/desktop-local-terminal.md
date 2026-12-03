# 本机终端｜验收与边界

## 复跑

- Linux 如果没有锁定的 node-pty 预编译，需要本机 Node 构建工具链（Python、make、C++ 编译器）供 `npm ci` 原生构建。Windows 使用目标架构的 Node/Electron，系统需支持 ConPTY。不要将其他平台的 `node_modules` 或单独一个 Windows EXE 搬过去复验。
- 从 `CodebaseAgent/desktop` 执行 `npm ci`、`npm run package:dir`。Windows 使用 `npm.cmd ci`、`npm.cmd run package:dir`，并用 `npm.cmd run package:win` 生成 NSIS 安装器。只在测试位置运行，不覆盖日常安装。
- 给 `CBA_QA_TMPDIR` 设置已存在的隔离绝对路径；`CBA_TERMINAL_PACKAGED_EXECUTABLE` 设为完整目录包（或测试安装）的实际可执行文件绝对路径，然后运行 `node test/e2e/desktop-terminal-check.mjs`。不设置 executable 则运行先经 `npm run sidecar && npm run build` 的开发应用。测试使用临时项目/linked worktree、隔离 HOME 和本地合成模型，既不写用户历史，也不接入正式提供商。
- Windows 另外以正常/最大化窗口、实际 PowerShell 检查 `Get-Location`、多终端、Ctrl+C、原生中文 IME、安装版打开和关闭正在运行的终端。Linux 有 GUI 会话时以本机安装工具链核对同样链路。

## 实测

- Mac ARM64、Electron 45.5、真实 PTY 与本机 shell：应用侧栏真实工作目录、linked worktree 隔离、图形输入以及 UTF-8 与 Chromium 受控 IME、PATH 上的 Git、Ctrl+C 中断真实运行命令、终端尺寸随分栏/全屏变化、直接关闭空闲 shell 与运行中的前台附着进程（不弹窗）、真实退出码、退出应用回收。
- 桌面会话切换与草稿提交不重绑终端；隐去工作区再恢复能看到期间输出（同窗口对话独立、超过回滚行数的输出仍传完）。另一个终端不显示前者的记录。＋只打开/聚焦首页，不启动 shell；首页的「终端」与「浏览器」同级。关闭末枚终端标签后收起面板，重新打开才创建一个普通新标签。分支不改 Agent、TUI、审批或存档格式。
- `package:dir` 生成的 Mac ARM64 目录包检查 ASAR unpack 中 native addon 和可执行 helper，并启动真实 shell 验证，不是只 `require` 模块。系统应用未更新。[新标签页的两个同级入口](desktop-local-terminal-launcher.png) · [Mac 目录包实机终端](desktop-local-terminal.png)。
- Windows ConPTY/实际 NSIS 安装器和系统级 IME、Linux 原生图形入口，尚无真机证据。Chromium 受控组合输入不等同操作系统 IME。

## 行高与字体

修前本机 Electron 的两条 CSP 同时生效，其中 `style-src 'self'` 拒绝 xterm 的 DOM 样式。实际 28 条样式拒绝，显示退化成比例 UI 字体，七个 i/M 宽 23.2/84.6 px，15 px 行盒不足以容纳 16.5 px 的字。xterm 6 当前未提供样式 nonce/CSSOM 钩子；按[上游问题](https://github.com/xtermjs/xterm.js/issues/4445)将应用本地页面的两个 CSP 合为一个，仅以 `style-src-elem` 允许动态样式元素，不放宽属性样式、脚本、连接、字体来源或其他资源限制。终端输出是文本和解析后的 ANSI 值，不作为原始 CSS 拼接。

改后 xterm 自身以 14 px 等宽字和 1.4 倍行高绘制并计算 PTY 尺寸。Mac Electron 在 100/125/150% 网页缩放和受控 Windows 标题区时，逐行间距约 22.0/22.4/22.3 CSS px，七个 i/M 同宽 59.0 px；连续三行中有颜色和中文。模拟标题区与缩放不代表 Windows 真机、原生 DPI 和系统 IME。

## 依赖及决策

- [node-pty](https://github.com/microsoft/node-pty) 1.1.0 仅在 Electron 主进程中按需加载；固定带 Windows/Darwin 预编译的版本，不把 addon 合进 JavaScript bundle。整个 native 模块从 ASAR 解包，并避免把包的加载路径先重写为 `app.asar.unpacked`；该版本自身为 macOS helper 转换路径。构建修复 [上游 macOS helper tarball 权限问题](https://github.com/microsoft/node-pty/issues/850)，在包内验证实际执行权限。
- [xterm.js](https://xtermjs.org/docs/guides/security/) 以文本/终端序列渲染输出，不把输出插入 HTML、接到窗口标题或系统动作。屏蔽 OSC 8 链接与 OSC 52 剪贴板；终端回执控制原生输出继续传输，xterm 只保留有界局部回滚。PTY 与 Agent 的权限、会话、网络及审批路径无依赖。
