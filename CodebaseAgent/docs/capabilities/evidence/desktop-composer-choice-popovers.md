# 本地桌面 · 模型与默认权限选择弹层

> 本页保留早期布局交付证据。2026-12-04 工作下拉的「凭据待确认」折叠组已按新需求退役，当前语义与复验入口见[工作模型可选性](desktop-model-picker-availability.md)。本页旧截图和旧包脚本只用于历史对照，不作为当前候选行为断言。

## 改什么

旧版在已经打开的应用弹层里再唤起系统选择框：几十个缺凭据项撑高、当前项不易辨认，权限三档的区别被藏在下拉外。现在保留输入栏的锚点、审批与设置语义，只替换这两个输入栏小面板里的选法。

| 项目 | 可观察行为 | 不变的边界 |
| --- | --- | --- |
| 模型 | 一个贴着输入栏的应用内面板，不再弹出第二层系统长表。按模型名、配置 ID 或服务检索，先显示「使用共享默认」和可选项，当前选择有勾。不可选项按现有凭据状态折叠，保留数量和说明；搜索可见匹配的待确认项，但不能点选。原选项失效时显示原因，必须由用户重选，不能静默降回默认。 | 尚未连接时的「首次发送时」／「下次续写时」仍只改变当前视图，选完回输入框，不会发送。重复显示名仍带不同配置 ID。凭据可尝试不等于线上可用；不按模型名字猜输入类型或隐藏 embedding/TTS，也不取秘密。已连接会话没有热切换入口。 |
| 共享推理 | 推理项在该面板的独立底部区，列表再长也不挤掉它；只显示配置已声明的可调级别和确认过的当前勾，现有无选项状态仍可读。 | 修改的是模型的共享配置，不是当前运行的实际推理。版本冲突重新读取但从不自动重试写。 |
| 默认权限 | 首发「默认权限」直接显示三项，每项都说明怎么审批；当前有勾，完全访问有低调警示。 | 仅影响之后新建会话，不改现有连接或恢复会话。仍调用原有宿主事务；提高权限仍由原生确认，取消/失败不乐观打勾。CBA 禁用的操作不会因完全访问变得可做。 |

未连接时，模型选择弹层在当前可用高度内保持固定尺寸，搜索框不随结果变动：无结果或只匹配待确认项，也只改变可滚的中部，底部共享推理保持可见。其他弹层保留自然高度。搜索初始焦点只接管仍留在弹层外壳的焦点；列表可用方向键、Home/End，Enter 只选模型，不提交消息。Tab/Shift+Tab 在搜索、列表、折叠区和共享选项间移动；Esc 恢复触发点，点击外部控件不抢它的焦点。IME 合成时不触发选择或发送。首发输入栏位置、自然发送、旧会话 ID、草稿和 TUI 写锁处理不变。

## 对照来源

- [Codex 官方模型菜单图](https://learn.chatgpt.com/use-cases/getting-started-with-daybreak-blue#check-access-in-codex)可见从输入栏开启、贴着触发器向上展开的模型列表与当前勾；这里只借锚点、选中层级，不接入示例的账号、Daybreak 或其他专有能力。
- [Codex 官方权限交互示例](https://learn.chatgpt.com/docs/permission-modes#choose-a-mode)把模式名称和区别直接放在同一面板。CBA 文案以本地 `src/approvals.rs` 的 Ask／Auto／FullAccess 为依据，不照抄其沙箱和网络承诺。
- [OpenCode Desktop 固定源码](https://github.com/anomalyco/opencode/blob/4e517ca4987fd57daffef1b47dd16c31c165b114/packages/app/src/providers/models/select-dialog.tsx)和[桌面改动记录](https://github.com/anomalyco/opencode/pull/55838)提供搜索、分组、当前标记和选后回输入的直接参考；不移植代码或图，未增加收藏、最近模型、在线接入或 provider 扩展行为。

## 复验

隔离 Chromium：`cd desktop && npm run typecheck && npm run build` 后用 `CHROME_BIN` 指定 Chrome 运行 `node src/renderer/composer-controls-check.mjs`。该夹具包含同名模型、长列表、凭据待确认项和真实设置契约的替身；校验默认折叠、手动打开再折回后立即检索可重新展开、检索、方向键、焦点、IME、取消和配置冲突，不使用用户真实配置。桌面真包、真实原生确认和 TUI 竞争另由独立复核记录，不能用浏览器替身代替。[输入栏原有端到端能力与基线](desktop-composer.md)。

## 同态真实 macOS 验收

基线 GUI 开发包 `20119ba` / asar `44dad43a8dbe186c9f7507c35d457d9e4ea3a3298845343e5b10b964aaa643d5`，最终选择器候选 `bdc2574` / asar `9ef99528ae312a7301fe3fe6040f092ca15500d6b2fb04778a3471fc1d1dcc03`；严格本地签名并使用同版 Rust sidecar。真的 Electron、Git 和独立的普通 CBA 进程，配同样的合成工作区和 loopback 模型，不使用用户账号或原图。基线 **5/5**，15 项同态 **7/7**、42 项压力 **7/7**、原输入栏日常七组 **7/7**。

| 对照（同窗口／主题／作用域） | 旧渲染表单 | 新同层弹出清单 |
| --- | --- | --- |
| 模型明色 1330×838 | [旧](desktop-composer-choice-popovers-images/before-01-light-1330-model-closed-native-select.png) | [新](desktop-composer-choice-popovers-images/after-01-light-1330-model-single-list.png) |
| 模型暗色 820×680 | [旧](desktop-composer-choice-popovers-images/before-02-dark-820-model-closed-native-select.png) | [新](desktop-composer-choice-popovers-images/after-02-dark-820-model-single-list.png) |
| 权限明色 1330×838 | [旧](desktop-composer-choice-popovers-images/before-01-light-1330-permission-closed-native-select.png) | [新](desktop-composer-choice-popovers-images/after-01-light-1330-permission-inline.png) |
| 权限暗色 820×680 | [旧](desktop-composer-choice-popovers-images/before-02-dark-820-permission-closed-native-select.png) | [新](desktop-composer-choice-popovers-images/after-02-dark-820-permission-inline.png) |

- 原生 `select` 列表属于系统窗口；旧前图只展示 Electron 中的表单入口，不拿它冒充实际展开菜单或比较 OS 菜单尺寸。新清单由应用绘制并实际打开。
- 第一候选真机抓到「打开、折回、搜索唯一不可用」异步 toggle 竞态，改同步 disclosure。随后量化第二候选搜索行在两个尺寸均跳 **52 CSS px**，固定菜单搜索行。最终两宽正常→只凭据→无结果→清空→单一可用时搜索行和整框上下沿均 **0 CSS px**，选中对号与焦点独立。压力验证 [39 条不可用配置的实际滚轮](desktop-composer-choice-popovers-images/after-02-dark-820-model-39-unavailable-scroll-only-list.png) 只影响结果区，不会推动输入或外框。
- 权限按钮确实抵达原生宿主确认并从测试夹具取消，原共享 Ask 不变；不是截取 OS 系统确认框。查找无匹配时 Enter 不会发消息。活 TUI 真实持有时零请求，保留草稿；退出后同 ID 对显式 Beta 只发一次且共享默认未变。系统级 IME 和 Windows 实机未测。

复跑入口是 `node test/e2e/desktop-composer-picker-check.mjs` 传 `--fixtures "$PWD/test/e2e" --packaged <Mac-app-executable> --artifacts <isolated-path>`；新包再设 `--candidate --stable-search --cli <independent-cli>`，压力额外 `--pressure`。两条均用独立 `CBA_QA_TMPDIR`；`desktop-composer-check.mjs` 兼容旧 select 与新清单，保留共享配置真实写盘、草稿、两端真锁与审阅布局的原断言。

视觉复核的取舍：减少到单条结果时会留下空位，优先保证搜索行不跳；主动展开待确认组时，正常与待确认列表仍可能各有细滚动指示，均在结果区内。并不宣称所有状态只有一根滚动条。
