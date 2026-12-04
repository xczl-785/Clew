# 只读文件工作区｜复验

## 设计依据

用户提供的 Codex Windows 文件目录、独立文件预览、预览＋右侧目录三种实图为布局依据。[Codex 命令公开参考](https://learn.chatgpt.com/docs/app/commands)支持工作台文件入口，[VS Code 导航参考](https://code.visualstudio.com/docs/editing/editingevolved)用可见路径区分同名文件。CBA 沿用自己的工作区标签轨和窄窗覆盖模型，不复制编辑或项目操作能力。主进程的系统定位只使用 [Electron `shell.showItemInFolder`](https://www.electronjs.org/docs/latest/api/shell)，没有通用文件关联入口。

## 入口与边界

- `desktop/src/main/workspace-files.ts` — `listWorkspaceFiles`、`searchWorkspaceFiles`、`previewWorkspaceFile`、`workspaceRevealPath`。现有工作台有类型的 IPC 按项目 ID 取实际目录，不能自行指定根。拒绝脱离根的路径、符号链接、Windows 流/保留设备名等；记录文件类型与文件句柄身份一致性检查。这是工作区路径边界，不是受对手并发重绑的通用文件系统隔离。
- 逐层浏览每目录最多检查 400 项；搜索名称/相对路径最多检查 6,400 条、240 个目录，最多显示 24 个结果，忽略版本库内部目录，不递归扫描常见依赖目录。达到上限或目录不可读时明确标为结果不完整；不索引、不读正文、不查询 Git。
- 预览限 UTF-8 文本/常见源文件 256 KiB，PNG/JPEG/GIF/WebP/BMP 5 MiB。Markdown 安全渲染、源码切换、本地相对链接复用相同文件读取边界；不会执行 HTML、加载远程图片或给外站链接开窗。PDF、Office、归档与其他不支持格式或超限文件只做身份／体积提示和显式系统定位，不打开文件关联。没有编辑、文件增删改、共享、自动监看或跨重启的标签持久化。

- 新标签输入 `相对路径:行号`（例如 `src/main.rs:42`）并回车；用鼠标或方向键选搜索结果也带行目标。同名或搜索只返回部分结果时，不把唯一可见的候选冒充全局唯一，需显式选择或输入正确相对路径。借鉴 [VS Code 的 file:line 定位](https://code.visualstudio.com/docs/configure/command-line) 和 [Codex 的 Go to Line](https://learn.chatgpt.com/docs/reference/commands)，不引入编辑器依赖。复用同一文件标签和原预览规则，查不到的多级相对路径可显式提交并由主进程报真实读取结果。目标按原始文本换行算，Markdown 切源码；不扩大读取上限，也不改 `open_in_cba`、编辑、对话链接、`@` 选择或 Git 差异。

## 复验

从 `CodebaseAgent/desktop` 运行 `npm run typecheck && npm run build`。设隔离绝对目录 `CBA_QA_TMPDIR`；`node --test test/workspace-files.test.mjs` 覆盖边界、大小、格式与上限；`node test/e2e/desktop-workspace-files-check.mjs` 用真实 Electron、Rust 和新建无 Git 工作目录，测试入口、目录、同名/中英路径、预览／源码、窄宽切换与焦点、超限／失效回退、跨实际工作树。可设置 `CBA_RENDERER_OUTPUT` 收截图。测试将 Finder/Explorer 定位动作替换为精确参数验证，不干扰用户系统窗口；原生 Windows 未实测。

Mac ARM64 实测：文件工作区 4 组、文件宿主 3 组；已有右侧工作区 6 组、公开 HTTPS／本机浏览器 6 组、真实终端 5 组通过。保留对应的宽窗双栏、暗色窄窗、同名搜索同态截图。未改打包与系统窗框，也未发布安装包。


### 文件跳行

同一脚本在 macOS ARM64 用实际 Electron 与 Rust 侧车验证：非 Git 目录、同名中文路径选择、Markdown 指定行实际进入视窗并复用标签、CRLF/空行/末行、无效与越界、不能定位的格式、缺失与根外符号链接、窄宽窗及输入草稿保留。该组无网络请求、文件未改。未验证原生 Windows。

`node test/e2e/workspace-source-line-receipt-check.mjs` 覆盖桌面 Agent 先开工作区内文件、读回 `ready`、再凭原标签 ID 调用 `workspace_control.activate` 定位。旧版在五行文件的第 5 行也回 `line_unavailable`；macOS ARM64 同源 Electron/Rust 红绿复验了 LF/CRLF、首行/末行、切回已有标签、Markdown 源码实际滚动、磁盘变化、无效行不换页，以及外部快照既有路径。已保留末行高亮和 Markdown 滚动截图；原生 Windows 待复验。

同一受控 Mac Electron/Rust 路径也验证直接 `open_in_cba(file,line)` 的回执。新开首行与同 ID 复用末行实际高亮才回 `line_status:presented`；越界和图片正常打开但回 `line_unavailable`。后台待看文件仍未载入；合成隐藏行标记、暂缓原预览 IPC 时分别如实报告未呈现和仍在加载。释放夹具 IPC 后仍走原有一次真实读取和定位，未将异步后的结果补写到旧回执。Windows 原生、实际仓库和真实模型自主选用仍待验。
