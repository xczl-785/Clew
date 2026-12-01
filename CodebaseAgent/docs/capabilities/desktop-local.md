# 本地桌面工作流

**使用入口：** [CBA Desktop 构建与使用](../../desktop/README.md)（源码运行：从 `CodebaseAgent/desktop` 执行 `npm run dev`）。无需另装或启动 CLI/TUI，也不会替换现有安装；桌面使用与当前版本对应的 Rust 程序，不回退到 PATH 上的其他 CBA，不启动监听服务。交互与共享边界由[桌面契约](../contracts/DESKTOP_CONTRACT.md)定义；[本机 App Server](app-server-stdio.md)负责会话执行协议，目录和历史由单独的受限读取入口投影。

## 项目与会话

- 主窗口只有一列项目侧栏。宽窗默认 208px，窄窗停靠时默认 192px；已有手动宽度仍保留，按窗口宽度夹紧。最小窗仍使用抽屉，项目展开与选择分离；展开按钮以开合文件夹表示状态，对话以左侧缩进区分层级，长标签保留完整悬停提示。会话标题、所属项目和操作各自成组，新对话与已有会话共用底部输入及最多 760px 的阅读宽度。标题和正文同属会话工作面；审阅仅在打开时分隔，标题工具与会话保持同一尺寸及焦点边界。
- 首次没有项目时可用系统目录选择器打开现有文件夹，或先进入模型设置；取消不登记项目。普通目录可对话，已有 Git 工作树可作为独立项目选择。工作区切换不迁移文件或会话。侧栏各项目独立展开，折叠不换会话或草稿；重新展开按需读取列表。已读取的空列表在切换项目或后台复读时保留空提示，初次读取仍显示等待状态。
- 会话列表从共享目录发现、分页读取；手动刷新及应用重回焦点会尝试更新受管目录与当前项目元数据。标题查找只查已加载标题；可分页加载更多。同名会话显示所属项目，改标题写共享目录；收藏和从桌面移除项目只改本机整理状态，不删除目录或会话。显式打开原目录可在桌面恢复；该桌面内仍有执行时不能移除。
- 历史只读浏览不占写权。普通 TUI/CLI 来源的会话在原 ID 上发送，无需接手。仅上次发送被实际写者阻止时显示占用提示，保留未发草稿；原端释放后主动重试，不抢锁、不探测实时占用或自动重发。不同会话可并行，审批、输入和输出按会话隔离。
- 「已归档会话」显示可分页恢复的共享归档，按当前项目已加载标题筛选，不搜索全盘或跨项目；恢复不创建新 ID，不删除或改写对话。桌面会话目录每页 45 条，底层分页接口上限每页 60 条；历史详情是响应分页，仍按完整校验读选中的一条记录，超过 64 MiB 明确拒绝，不是磁盘级分页或全库检索。

**证据：** [目录与详情](evidence/desktop-catalog.md)、[跨客户端发现](evidence/desktop-catalog-auto.md)、[会话生命周期](evidence/desktop-lifecycle.md)、[侧栏项目展开](evidence/desktop-project-disclosure.md)、[主窗口布局](evidence/desktop-workbench-layout.md)、[首启与真实占用](evidence/codex-gui-closeout.md)。

## 对话、输入与审批

- 主栏呈现流式回复、运行/待批/失败状态与可折叠工具过程；跟随尾部时接续新消息，滚读旧页或选中文字不抢阅读位置。对话内查找只查已加载的消息正文、工具标题；可翻旧页、跳匹配、回最新，不查工具参数、输出或其他会话。
- 草稿与项目/会话分别保存，恢复草稿不发送。运行中可停止、插话或向下一轮排队；已接纳不等于已写入或完成，以 Rust 回执为准。输入栏「＋」查看[项目 Skills](skills-local-packages.md)和引用工作区文件，`@` 查询当前连接绑定目录的路径；只把相对路径或唯一可用的 `$name` 放入草稿，不上传、自动发送或授权。只有当前父会话有真实记录的[子代理](subagents.md)才可按准确 ID 只读查看。
- 输入栏模型选择仅覆盖首次发送或下次重连，不热切活连接或保存为共享默认；相邻思考等级只为确证支持的配置显示可写选项，写的是共享配置，当前运行沿用原快照。新会话默认权限入口在输入框左下，与 CLI/TUI 共用，既有权限确认不变。
- 输入栏右侧圆环显示当前连接最近的输入估算/有效容量；没有有效样本或压缩期间不显示旧数。独立 `/usage` 查[已记录的主会话用量](model-services.md#ms-019-模型用量与缓存命中观测)，不发模型，不代表容量、余额或费用。
- 审批展示真实对象、工具、原因和宿主读写范围；没有范围不猜。可展开详情，原有允许一次、拒绝、结束本轮都作用于当前请求；查看详情和切会话不是批准。Rust 执行授权及工具结果不归 GUI 决定，见[命令与权限审批](restricted-commands.md)。
- 回复按 Markdown/GFM 安全渲染，不执行 HTML 或代码块，不自动加载远程图片。可复制原消息或眼前代码段；外部 HTTP(S) 链接须用户点击并经本机确认才交浏览器，不打开本地路径或自定义协议。

**证据：** [查找、用量和审批](evidence/desktop-experience.md)、[输入栏、选择器和共用设置](evidence/desktop-composer-settings.md)、[模型与思考](evidence/desktop-ariadne-alignment.md)、[上下文数据](evidence/desktop-context.md)、[技能和只读子会话](evidence/desktop-session-extensions.md)、[窄窗防误发](evidence/desktop-drawer.md)。

## 设置与模型

- 设置是独立页面，宽窗左侧分类、窄窗顶部导航；原会话、草稿、审阅和实际运行不因进出设置而改变。主题、布局、正文/代码字号、圆环显示、发送键和运行中的跟进默认值属于本机桌面。快捷键可按动作或当前平台键序查实际绑定，不改键；改跟进默认不改既有队列。
- 「工作区与目录」可用原生选择器打开目录、复制已登记的路径或改本机显示名，不扫描 Git。配置来源展示固定位置，区分共享配置和桌面状态，不读取正文、环境值或凭据，也不推断某个 CLI 的自选配置。「权限」区分共享新会话默认与当前运行态；不将默认冒充有效执行权限。
- 模型管理可从设置或未配置入口直达。固定服务先在隔离掩码字段填 API Key 并保存，允许真实零模型；目录请求失败不使已保存配置失效，可在服务行重试。手动模型管理与首次连接分离；自定义服务可配置地址、协议和模型。已有环境变量引用保持兼容，普通 GUI 不新建或改绑，也不自动迁移。
- 检查到配置或凭据不等同连接成功；需要联网的目录刷新和已保存模型测试须确认目标。配置冲突由共享版本校验处理，密钥不进入主渲染器或配置明文；系统凭据与跨进程访问边界见[模型服务 MS-004](model-services.md#ms-004-单一配置提交与独立凭据基础)。
- Windows 上，服务页和模型选择器共用绑定 ChatGPT 账号的本地授权状态。就绪的模型可选，其他状态显示具体原因。服务卡片支持确认断开，保留模型配置和历史。远端撤销未确认或共享用量已达上限时显示「管理用量」。
- 模型设置、输入栏和保存校验使用与当前服务匹配的目录档位，并保留适用的官方参考和自定义声明。档位未知时使用服务默认。界面读取目录缓存和绑定账号状态时无需请求模型服务。
- 通用 → 通知可开启本机后台通知，默认关闭；窗口不在前台、应用仍运行时才提醒真实完成或待审批。不含正文、标题、路径或审批细节，不补发历史；点击只打开原会话，不发送或审批。系统投递仍取决于本机权限、打包方式等，见[后台通知的复验与平台边界](evidence/desktop-background-notifications.md)。

**证据：** [设置路径和状态恢复](evidence/desktop-continuity.md)、[本机设置与筛选](evidence/codex-settings-s1.md)、[当前设置对照](evidence/codex-settings-content.md)、[模型接入与凭据隔离复验](evidence/model-connection-astra6-delivery.md)。

## 工作树审阅

- Git 根目录可审阅整个本地工作树相对 HEAD 的改动，含暂存、未暂存和新文件；尚无首个提交时也显示实际工作树内容。不是[单轮编辑净差异](coding-edits.md)。标明二进制、截断、失效或非 Git；上限为 1,200 路径、单个 diff 192 KiB、画面每页 150 行。
- 按行反馈只加入当前会话草稿，不发送或写工作树。可显式在固定的文本编辑器中打开合格文件，不执行文件关联程序；Git 读取禁外部 diff、textconv 和清理过滤器。只接入已有工作树，不创建工作树、提交、合并或删除，也不给渲染器通用 shell 或文件访问。

**证据：** [工作树审阅](evidence/codex-main-visual-stage4.md)、[`workspace-review.test.mjs`](../../desktop/test/workspace-review.test.mjs) 中的 `reads do not execute repository's external diff or clean filter`、`before the first commit review compares the working file, not just staged bytes`。

## 平台、证据与回归

macOS 开发入口与本机目录包、真实 TUI/Rust、合成模型和原生对话框返回分别记录，不据此声称真实厂商、默认 Keychain 真写入、系统级输入法、安装签名/公证或 Windows 实机通过。Windows 普通主题的原生窗口按钮在独立顶区，会话标题和操作在下一行，应用菜单默认隐藏、Alt 调出，可用 `--cba-native-titlebar` 回退；[原生窗口与未验范围](evidence/desktop-windows-chrome.md)与 Mac 结论分开。

- 会话与权限变动：对照[独立桌面验收](evidence/desktop-acceptance.md) DQ-01/03/04/05 与[收尾真实场景](evidence/codex-gui-closeout.md)，重点核原 ID、草稿、并发审批和实际落盘。
- 设置与凭据变动：[`settings-search.test.mjs`](../../desktop/test/settings-search.test.mjs)、[`credential-input.test.mjs`](../../desktop/test/credential-input.test.mjs) 定位匹配范围和隔离边界；[桌面自检](../../desktop/README.md#工程自检)提供命令。不把定位的测试当成新运行结果。
- [范围与非目标](../practice/cba-desktop-gui.md)、[视觉计划及逐批证据](../practice/cba-desktop-codex-visual-plan.md)、[既有基线、构建和测试记录](evidence/codex-gui-closeout.md#此前已保留的基线与集成实测)，不属于日常使用步骤。
