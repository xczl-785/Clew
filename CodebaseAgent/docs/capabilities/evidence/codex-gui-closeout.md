# CBA Desktop 收尾：第一次打开、真实占用、审批信息

用户认可本轮 GUI 效果后，最后一波只核三处紧邻正常使用流程的显示，不增业务功能：[设置页内对照](codex-settings-content.md)、[主界面视觉计划与此前证据](../../practice/cba-desktop-codex-visual-plan.md)独立保留。

- 无项目才显示「打开一个项目」；原生目录选择器仍是唯一目录选择者，取消不能注册项目。模型入口仍能进入已认可的设置。选定后才进入该项目的输入工作区，不增加示例项目或自动会话。
- 普通 CLI/TUI 来源的现有会话按原 ID 打开，来源不是占用。仅当宿主确实拒绝续接时才在当前草稿旁说明上次碰到另一个客户端，占用未实时探测。失败不送草稿；另端释放后由用户按原动作重试，不抢占，也不换会话 ID。
- 待审批卡片按操作对象和真实工具、原因/真实请求范围、详情与原有操作看。不将请求范围当成已获授权；没有宿主范围便说明，不猜测。允许一次、拒绝、结束本轮及原状态/权限语义不变，外观不会把允许一次升级成默认危险动作。

这波只使用稳定 GUI 分支的现有实现与独立开发环境，统一验证后合并到 `master`，保留用户验收路径。本次不为相似性引入通知、改键、主题、CLI 占用探测或新权限。

## 单次 macOS 开发版验收

在独立干净的合成项目与数据目录运行实际的 `npm run dev`（Electron 45.5.0，macOS arm64，真实 Rust 进程和独立 PTY TUI；退出码 0）。四组行为均无整窗横向溢出（截图检查视口宽度等于文档滚宽）。只在日常可用的浅色宽屏和深色窄屏等代表状态留图，未重验 Windows 或打包。

| 场景 | 直接证据及结果 |
| --- | --- |
| 第一次打开 | [窄窗无项目](codex-gui-closeout/01-680-light-no-project-first-start.png)、[选择目录后](codex-gui-closeout/02-680-light-native-chosen-project.png)。仅用模拟返回值驱动系统目录框（未对原生框做屏幕点击）；取消不登记或发送，选择后在实际合成 Git 根目录中就绪。 |
| 普通 TUI 历史 | [宽窗无占用提示](codex-gui-closeout/03-1200-light-normal-tui-history.png)。直接续聊并写入原会话 ID 一次；不因 TUI 来源制造只读或占用提示。 |
| 实际并发写入 | [窄窗深色占用提示](codex-gui-closeout/04-680-dark-true-active-tui-writer-conflict.png)。真实 TUI 进程持有同一会话时，GUI 禁止该次发送、不改原记录，保留完整多行草稿；释放后重试，只向原 ID 写入一次。 |
| 两个真实待审批请求 | [宽窗第一项](codex-gui-closeout/05-1200-light-real-approval-first-scope.png)、[窄窗深色第二项](codex-gui-closeout/06-680-dark-real-approval-second-scope.png)。分别显示各自文件和宿主返回的唯一真实范围；详情焦点上的 Enter 不批准。拒绝第二项后第一项仍待定，分别拒绝后两组文件、Git 和配置均未改变。 |

四个 renderer 文件的 SHA-256 与最终开发源码逐一核对。另过桌面 TypeScript、四文件格式和 Git diff 检查。仅模拟本地模型响应及目录框返回；不使用真实凭据、真实账号或用户项目，不把此次行为验收当成 Codex 像素级对齐或原生系统窗口验收。没有新增底层能力，未核实部分按规划原样保留。

## 此前已保留的基线与集成实测

以下只对应当时的构建和测试，不作为当前安装指令或新版本验收。较早的桌面功能基线为 `4065e9e`，随后在独立 GUI 分支推进；[整界面精修](desktop-polish.md)、[早期视觉对照](desktop-visual-stage1.md)及[可见差异计划](../../practice/cba-desktop-codex-visual-plan.md)保留各批设计与截图。

- 视觉一期集成候选 `4b8c229`：Mac 实包 asar SHA-256 `5f50d548a39045a8893730b2e2e00d058d51ebca3818edea8a122ac78d61b871`；生命周期 14/14、基础工作流 11/11、查找/用量/审批 5/5。早期窄窗侧栏误发另见[防误发证据](desktop-drawer.md)；此候选不构成发布或 Windows 实测。

2026-11-30，macOS arm64，本地 `cargo test --offline --workspace -- --test-threads=1`：83 个 harness 结果合计 **1,713 通过、0 失败、21 ignored**。这是 Rust workspace，不含 Electron 实操；ignored 未计入通过。Rust 格式检查、桌面 TypeScript、桌面格式检查和生成 release 目录包均完成。宿主 8 项、工作树 5 项、对话投影 4 项、Markdown/审批摘要 5 项均通过。应用没有使用账号或付费模型；合成服务用于验证整个 GUI 到真实 Rust、真实 git 仓库与独立 CLI 的路径，而不是回答质量。最终打包哈希、实测平台和可视证据详见[独立验收](desktop-acceptance.md)。

2026-11-30 入栏选择器、项目技能/会话子代理与 Windows 窗口代码的同一整合候选 `7fc1aa0`：严格检查本地 Mac 目录包签名后，独立真窗 45/45（技能与子记录身份 3、基础精修工作流 11、选择器 7、查找/用量/审批 5、生命周期 14、窄窗抽屉 5），各套零退出。使用合成工作区、loopback 模型及独立 CLI；自动化不能代替视觉复核，界面对照见[选择器](desktop-composer-choice-popovers.md)与[会话扩展](desktop-session-extensions.md)。该 Mac 包未走 Windows 叠加分支，系统级 IME 同样未实测。
