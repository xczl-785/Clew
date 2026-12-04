# 右侧工作区｜对照与复验

## 对照

用户提供的 Codex Windows 分栏、全屏实图为外框参考。分栏保留紧凑标签轨和扩大、收起；全屏保留正常项目侧栏，系统标题栏单独在上方，内容区同一栏排列当前会话标题、标签和「退出全屏视图」，其下细线和偏上居中的首页。对话标题栏下沿只在并排分栏时显示；Windows 系统按钮下的顶部边界另行淡化，不改变拖动区。按用户要求不做右下浮动聊天。首页可[找本地文件或打开网址](desktop-workspace-files.md)，不查 Git 改动。Git 改动从会话顶栏的「查看差异」图标进入，文件选择留在审阅页。

## 核心交互

| 场景 | 呈现与断言 |
| --- | --- |
| 打开右侧工作区 | 工作区隐藏时，用会话标题右侧的「打开右侧工作区」图标打开；打开期间不显示该图标，收起从工作区内操作。收起时原入口重新出现。进入当前范围的标签状态；没有标签时，新建一个「新标签页」。宽窗独立分栏，滚动和缩放不改对话草稿；已开工作区缩窄自动隐藏；仅窄窗手动打开时使用原生覆盖层，按 Escape 关闭并还焦点。 |
| 全屏视图 | 「扩大工作区」让工作区占满项目侧栏之外的内容区，不进入操作系统全屏、不遮住或调暗宽窗侧栏，也不保留背后的对话。可从侧栏切换会话和打开设置；跨会话不带走标签/草稿。「退出全屏视图」和 Escape 还原到分栏或常规窄窗覆盖层，归还焦点，保留活动标签、审阅选中和滚动、原分栏宽度与对话草稿。窄窗侧栏仍按抽屉工作。 |
| 标签 | ＋只打开/聚焦新标签页，首页提供[「文件」](desktop-workspace-files.md)、[「终端」](desktop-local-terminal.md)和[「浏览器」](desktop-browser-preview.md)卡片；当前工作树改动从会话顶栏进入，记录过的本轮差异从对应消息进入。相同变化来源聚焦同标签；不同来源并列。关闭非当前标签不切换内容；当前页关闭时选邻页；关最后一页则关闭整栏、返回对话，再开才创建首页。独立收起整栏不等于关标签，再开恢复原页。 |
| 工作树差异和本轮报告 | 「查看差异」图标打开「更改」标签，显示本地工作树的未提交改动（含用户修改）；有据可查的本轮回执独立打开，并说明这是记录时点而非当前工作树。报告确切内容缺失时不提供误导入口；不借随后工作树内容重算。只读报告没有回滚、暂存或写文件按钮。 |
| 边界 | 位置、活动页、未提交行反馈仅当前项目、实际工作目录和会话视图有效。工作树行反馈只进入当前绑定的可写草稿，不发消息或改变权限；归档仅查看。窄窗若有真正待批，提供返回对话入口，不代批。 |

## 复验入口

在 `CodebaseAgent/desktop`：`npm run typecheck && npm run sidecar && npm run build`。以隔离绝对路径设置 `CBA_QA_TMPDIR` 后执行 `node test/e2e/desktop-right-workspace-check.mjs`；可用 `CBA_RENDERER_OUTPUT` 收实际截图。`CBA_CHROME_BIN` 指向本机 Chrome 后可运行 `node test/e2e/windows-chrome-layout.mjs` 复验 Windows 标题栏形状的内容布局，不替代原生 Windows。前一条使用真实 Electron、对应 Rust、临时 Git 工作树和合成模型；不接触个人工作区历史或主应用。

## 实测记录

- 真实 macOS Electron＋同源 Rust：外层六组路径通过，包括分栏、扩大和窄暗覆盖下关闭最后一页、回原对话与焦点、重开恰有一个新标签页、保留草稿；还验证顶栏的图标及键盘进入审阅、分栏/覆盖/全屏都不显示工作区打开入口、从内部收起后用原处图标键盘重开会恢复文件与滚动、键盘换页与调宽、设置返回和 Escape 逐层退出。旧版在关闭最后一页的断言中仍留在扩大视图，定向回归能检出旧行为。
- 真实临时 Git 工作树：在审阅页选中并打开已变更文件，行反馈进入原草稿而未发送；另一个关联 worktree 不承接旧页。真实已批准的补丁回执仍显示原报告，手工产生的后续工作树差异只在「更改」，同时两标签可见。归档从设置打开后可读，不能添加行反馈或发送。窄覆盖可退回真实待批请求，不代批。
- 既有桌面对话体验 E2E 通过（记录、查找、分页和滚动、审批），工作树只读边界 5 项，桌面宿主 34 项；类型检查与 renderer 构建通过。Rust 后端无改动。Windows 标题栏形状在 Chromium 以 1466/900/680/420 px、36/48 px 顶部保留区核对：标题栏拖动区仍在其上，工作区在其下，退出按钮触达且无聊天残留。另在 1330 宽度亮暗两态，分栏与收起时对话标题栏位置和高度不变，下沿只在分栏可见、与右侧标题栏下沿同色；Windows 顶部描边半透明，左侧描边和非 Overlay 窗口不变。未实测 Windows 原生窗口、DPI 或系统按钮。

历史 Mac 外框对照（顶栏图标、首页卡片以当前规则为准）： [宽亮首页](desktop-right-workspace/01-wide-home.png) · [扩大](desktop-right-workspace/01a-expanded-home.png) · [窄暗全屏](desktop-right-workspace/03a-narrow-expanded-dark.png) · [工作树审阅](desktop-right-workspace/02-wide-worktree.png) · [窄暗覆盖](desktop-right-workspace/03-narrow-home-dark.png) · [本轮报告与工作树分标签](desktop-right-workspace/04-recorded-turn-alongside-worktree.png)。


## 缩窄自动收起（2026-12-04）

- 根因追溯：`ffbd3a6` 将已开分栏随 ≤750 px 自动转成 modal；`b0a6972` 已把主动扩大放回工作台网格，但普通分栏仍沿用自动 modal。top-layer 的 `inset: 0` 不受 `#root` 的 Windows 标题带 padding 约束，右上控件因此可进入系统按钮带。原 Windows 现场未在本机原生重现；这里由状态转换红测和模拟标题带几何验证原因。
- 修正在现有展示所有者：显式打开意图与实际可见分开；缩窄只暂停，拉宽恢复，不写标签/原生资源生命周期。用户明确收起或切会话清除恢复意图。用户窄窗手动重新打开仍可用，但 modal 自己消费同一个原生标题安全带。自动恢复不执行 dialog 自动抢焦点；设置/审批继续优先，左侧栏不联动。
- `test/e2e/workspace-narrow-resize-check.mjs` 的红测在旧代码等待隐藏失败，实际仍是 open dialog。修复后真实 Mac Electron 六组通过：普通和扩大恢复、相同选择/草稿/焦点、手动关闭不复活；手动窄窗标题带；原生 Guest ID/内存状态不变、真实 PTY shell/附着任务继续、受控模型持续；设置和审批不被抢；切会话不继承面板，原会话手动再开仍用旧 Guest。
- `windows-chrome-layout.mjs` 通过：宽/扩大原回归及手动窄 modal，在 690/420 px、36/48 px caption、inline/inset 两种模式下，工作区头部与操作不侵入原生按钮带。它是 Chromium 布局模拟，不是 Windows 原生窗口验证。
- 相关回归：`desktop-right-workspace-check.mjs`、`desktop-workspace-files-check.mjs`、`desktop-browser-preview-check.mjs`（缩窄后改为明确重开）通过；V1 `workspace-lifecycle-check.mjs` 完整链通过（前台焦点信号为既有受控 QA 模拟，未冒充真实 OS 激活），宿主 shell 55 项通过。旧夹具的首页 3 卡断言与文字「更改」入口更新为当前 4 卡/图标入口，不改产品行为。类型检查和 renderer 构建通过。
- 本次未改 Rust。Electron 使用 V2 在合并提交 `d64f4bc` 后的 sidecar 构建副本，至基线 `20e22b8` 的 Rust 源码差异为空；原件/副本 SHA-256 均 `ea900e39b92f12e744490f7bc38a1b601f6b18f6d6290c92989d20ba59f96a6e`。QA 使用独立目录、临时 Git 项目/用户配置/loopback 服务，不操作用户运行实例。
- Windows 用户复验：拉最新主线，从 `CodebaseAgent\desktop` 执行 `npm.cmd run dev`，开浏览器/文件/终端后分别在普通及扩大视图缩窄、拉宽；窄窗手动再开和收起后再拉宽；核对系统最小化/最大化/关闭可用、未出现右上重叠、原页/终端任务仍在。原生 Windows、多显示器 DPI 与真实系统按钮点击仍未测。
