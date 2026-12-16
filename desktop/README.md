# Clew Desktop

桌面端是本地 Clew 的另一个客户端。CLI 与桌面应用可分别使用，无需把 CLI 加入 PATH 供桌面查找。应用将与这一提交对应的 Rust 程序随包放置。没有公共监听端口，不需要单独启动服务。

## 从源码运行

从仓库根目录进入 `desktop`。机器需有支持本工程的 Rust/Cargo、本机编译工具、Node.js 22.18+ 和 npm；可选 Git 用于查看工作区改动，“在编辑器打开”优先使用 Visual Studio Code，未安装时 macOS 用 TextEdit、Windows 用记事本（不会按文件类型执行）。首次安装依赖或编译可能需要网络。若已开发安装 CLI，无需卸载、重新配置或拷贝它。

```sh
npm ci
npm run dev
```

要生成自包含的本机未签名目录包，运行 `npm run package:dir`；产物在 `release/`。该流程是本地构建，不是签名、公证、自动更新或向系统安装。Rust sidecar 的开发/打包脚本只写本项目暂存目录，不改用户 PATH 或已安装的 CLI。Windows 采用同一工程的 MXC helper 布局。请在本机 PowerShell 中使用 `npm.cmd ci`、`npm.cmd run package:dir`，以与原生 Rust/MSVC 工具链同架构的 Node 构建。运行生成的 `release` 子目录里的 `Clew Desktop.exe`，保留整个目录，不要单独搬走 EXE。Windows 隔离复跑步骤和各平台实际覆盖范围以[验收记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-acceptance.md#windows-本机目录包待验)为准。

在 Windows x64 上运行 `npm.cmd run package:win` 可在 `release/` 生成 NSIS 安装包。首次安装可在向导中选择目录，现有安装按已登记的目录更新。

`npm ci` 安装 Electron 的 npm 包。两个打包命令都会在编译前准备锁定版本的 Electron 运行时，优先复用已安装的运行时或下载缓存。首次没有对应缓存时需要访问 Electron 的下载源。

Windows 可双击工作区根目录的 `package-clew-desktop.cmd`，依次安装依赖和生成安装包。脚本启用 Electron 下载代理，优先使用已有的 `HTTP_PROXY` / `HTTPS_PROXY`；只设置其中一个时复用于另一个，均未设置时默认使用 `http://127.0.0.1:7890`，运行前需启动代理。配置仅在脚本及其子进程内生效，不读取 Windows 系统代理。直接运行 npm 命令时，需自行设置这些变量以及 `ELECTRON_GET_USE_PROXY=1`。

`npm ci` 会清理 `node_modules` 内的 Electron 运行时，但不会清理默认位于 `%LOCALAPPDATA%\electron\Cache` 的下载压缩包；打包时会校验并从缓存重新解压相同版本，无需重复下载。若自行设置 `electron_config_cache`，应指定 `node_modules` 外的持久目录。

> 本页中的固定提交验收链接是历史证据，不是当前平台已通过的声明；当前待验范围见 [STATUS](../docs/STATUS.md)，复跑使用当前源码脚本。

## 第一次打开

1. 从工作台打开「设置」或「配置模型」，两者都直达「模型与接入」页面。切到「服务」，可连接已支持的接入或「添加自定义服务」并填写首个模型。也可以先打开项目、写草稿，完成后返回原对话再主动发送，不会自动重发。已配置的模型沿用 Clew 的用户级配置；可在「模型」切共享默认，不改变已连接会话。
2. 连接受支持的固定服务时，先在受保护的掩码字段填 API Key，保存后再刷新或管理模型。不在普通 GUI 新建/修改环境变量引用；已有配置继续兼容。不要把密钥填到聊天或项目文件。保存不等于连通；模型「测试连接」需确认目标，不创建会话。远程地址用 HTTPS；本机 HTTP 使用数字回环地址。凭据与配置的边界见[桌面能力](../docs/capabilities/desktop-local.md#设置与模型)。
3. 选择本机项目文件夹，或打开 CLI 已有会话所在的项目。普通文件夹可以对话；选择 Git 工作树根还可审阅相对 HEAD 的全部改动，不只当前轮。
4. 上次的有效项目、历史或未发送草稿可安全重开；查看不抢 CLI 写权，发送才尝试获取原会话写权。活动写者离开后可继续；没有隐式发送。运行失败后按提示检视接入或主动取回该轮输入，不覆盖更新的草稿。

### 网页预览

打开项目，从会话顶栏打开右侧工作区，点击＋，直接在新标签输入网址，也可以点「浏览器」卡片。输入完整的公开 HTTPS 地址后回车或点「打开网页」；常见裸域名需显式选择「打开网页」，再补 `https://`，避免把同名文件当网站。首页同一输入框可按名称或路径找普通文件；Git 改动从会话顶栏的「查看差异」图标进入。本机预览先启动开发服务，再输入 `http://localhost:5173/demo` 等本机地址。可在网页内直接操作，也可后退、前进、刷新。切换公网/本机需手动输入，切换后当前标签使用新的独立网页会话；若要把原页留着，另开浏览器标签。公网明文 HTTP、内网网址、无效证书、下载或弹出新窗均不放行；不沿用 Chrome 登录和浏览资料。收起或换会话不重置，× 关闭，退出应用不恢复。见[网页预览复验](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-browser-preview.md)。

### 本地文件工作区

会话顶栏打开右侧工作区，点击「文件」，或在新标签输入文件名/相对路径。目录可逐层展开，文件打开独立只读标签；预览的目录图标在宽窗切换右侧文件树、在窄窗往返文件预览和目录。支持普通 UTF-8 文本、源码、Markdown 预览及源码、常见位图；不能预览的文件可在文件管理器定位。不要求 Git，不编辑或执行文件。见[只读文件复验](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-workspace-files.md)。

## 本机终端

打开项目后，从会话顶栏打开右侧工作区，点击「新标签页」里的「终端」。它与「文件」「浏览器」并排；右侧 ＋ 只打开或切回新标签页，可从中另开一个终端。收起面板或切会话不关闭；点标签 × 会直接关闭该终端并停止里面运行的程序。在终端里有焦点时，Esc 交给终端程序；退出全屏可点右上按钮。它与系统终端一样使用本机用户权限，但不是 Agent 工具；命令不会送给 Agent。Windows 使用系统 PowerShell/ConPTY，macOS/Linux 使用本机 shell。平台构建和复验入口见[本机终端](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-local-terminal.md)。

[独立使用旅程与限制](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-standalone.md) · [设置及模型接入](../docs/capabilities/desktop-local.md#设置与模型) · [能力与范围](../docs/capabilities/desktop-local.md) · [范围与取舍](../docs/archive/plans/cba-desktop-gui.md) · [验收与平台限制](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-acceptance.md)

## 共源 H5 预览

在本目录运行 `npm run preview`，打开 <http://localhost:4176> 查看正式界面的预览基线。探索新需求可运行 `npm run preview:experiment -- create <需求名>`，再用 `npm run preview -- --experiment <需求名>` 启动独立副本（默认 4177）；用完退出，正式落地后按实际结果同步基线。宿主、网页区域和发送结果使用隔离示例，不连接真实模型或本机用户数据。编辑、验证与清理方式见[预览说明](preview/README.md)。

## 工程自检

在本目录运行以下命令。前四个不启动真实账户，也不把示例写入系统剪贴板。真实桌面 E2E 是另一个入口，使用隔离 HOME 和本机合成模型；见[独立验收的复跑命令](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-acceptance.md)。

```sh
npm run typecheck
npm run test:shell
node --test test/model-settings.test.mjs test/workspace-review.test.mjs test/renderer/session.test.mjs test/renderer/conversation-find.test.mjs
node scripts/test-rich.mjs
npm run format:check
```

定向 renderer 检查统一放在 `test/renderer/`；原生或隔离集成检查在 `test/e2e/`。模型设置按责任复验，不再运行旧的全页 `model-management-check.mjs` 与内联表单 `model-management-parity-check.mjs`。旧脚本的完整历史可从 Git 查看；它们各自假定首次自动选默认模型、行内配置与断开后仍保留关联模型，这些不是现行契约。

- `test/e2e/desktop-explicit-startup-model-check.mjs`：原生首次配置保留草稿，显式选择后才发送，选定后保存工作选择，以及显式设为共享默认。
- `test/e2e/service-credential-management-check.mjs`：原生取消、并发版本冲突、按服务断开、保留历史和其他服务；ChatGPT 解绑不撤销共享授权。
- `test/e2e/model-intake-renderer-headless-check.mjs`：现行服务弹窗、未保存端点保护、目录错误 401/403/404/超时及隐藏供应方原文、重试、取消时焦点恢复、显式添模不改变默认、精准 IPC。
- `test/renderer/gemini-settings-check.mjs`：Vertex ADC/Key 与 Developer 独立接入和断开、目录失败保留模型、搜索、密钥替换、中英繁与窄窗。新版按服务弹窗与独立模型页交互。
- 协议与能力单项继续由 `test/e2e/model-protocol-choice-headless-check.mjs`、`model-tool-image-renderer-headless-check.mjs`、`model-custom-tools-renderer-headless-check.mjs` 复验；旧大脚本里的历史 UI 细节不视为新版逐断言回归。

Rust 部分从上一级 `Clew` 执行 `cargo test --offline --workspace -- --test-threads=1`；首次运行前须已取得 Cargo 依赖。
