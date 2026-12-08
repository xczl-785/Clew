# CBA 右侧工作区展示：实现偏差与约束复审

**性质：审计与待裁决建议，不是新契约。** 基线 `5c7533b2b0b2a6a63c916e0a513f8a7b759af58f`，Electron `45.5.0`。本次未改产品，不把实验或现有实现反推成产品限制。现行要求看 [Desktop Contract §11–15](../../contracts/DESKTOP_CONTRACT.md)；公网及操作权限的完整专项仍见[原 Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#审视审视限制的边界)。

## 会改变方向的结论

1. **本地 HTML 能读，不等于具备网页预览。** CBA 从第一版就按 `file` 对接文件、按 `web` 接合规 HTTP(S)；外部授权直开只增加了路径的可信读取与快照，从未加入本地网页呈现能力。不是系统刚好把同一请求降级成源码，也不是整个右栏不能处理 HTML。用户在 Codex 看网页的请求应能明确指定“页面”，查看同一对象的源码并跳行仍是另一个行为。
2. **显示权、源任务身份和操作权应能各自说清。** 目前 workspace query/activate/close 及授权外部文件借用 `BrowserControl` 的 binding 才能确定来源，不能直接删除它：它现在确实是合格手动 Start 的 owner。下一步如替换，可让现有宿主承接这条已核实任务事实，让工作区、网页执行分别使用；不削掉源会话验证，也不加第二层审批。
3. **同样一条 `show` 在不同 UI 状态中含义不同。** 未打开的窄窗会打开原生 modal，不能假设安全/不抢焦点；但用户已经手动打开或扩大右栏后，切换内部标签不是同一件事。源代码现在一律否决两者。审批/设置与真实不可见有另外的正当理由，应当分别判断。
4. **最明确的原型残留不是安全边界，而是不区分事实的计数和回报。** 同一轮对一个已打开地址重复发 4 次会全部复用、没有新增 Guest 或网络请求；第 5 次却叫 `client_unavailable`。另有 V0 成功字符串、模糊 tab 名、行号与准备完成混淆。应明确哪些在生产被用、哪些只是协议兼容/旧测试，不为了整齐一刀切。

## 独立的行为维度

| 维度 | CBA 基线 | 可类比的外部证据与限度 |
| --- | --- | --- |
| 资源与表示 | `file` 是同一 repo 相对源文件或受管读取的真实本机绝对文件；`.html/.htm` 只是源文本。`web` 输入必须是合规 HTTP(S)，没有本地页面地址或单独渲染选择。`changes` 读绑定 Git 工作树的当前变更；`turn_diff` 用本轮真实、精确的编辑结果，两者不能互代。 | 用户提供的 Windows Codex 实测：同一个本地 HTML 以 `browser.url=file:///…` 打开，浏览器列出真实页面标题，随后可按原 `tabId` 切回；自动化绑定被拒。另用 `file.path+line` 会让浏览器退到后台，但没有独立读取编辑器光标行。官方 [Codex Browser](https://learn.chatgpt.com/docs/browser) 提到按文件打开页面、和代码差异对照；不是该文件的脚本、网络或本地资源授权证明。[VS Code 1.121](https://code.visualstudio.com/updates/v1_121/) 与[当前 Integrated Browser](https://code.visualstudio.com/docs/debugtest/integrated-browser) 也把正常的 HTML 编辑和明确打开网页分开。 |
| 放置 vs 归属 | CBA 不接受模型填 `threadId/project`。真实连接/工作台文档/工作树/来源会话确定 owner；默认 `background`，新增表项但不展开或切用户已有选中页；目标视图为空时可先有内部选中值。`show` 只申请显示，不换会话或强激活窗口。 | Codex 接口 `placement:right` 是放置，省略 `threadId` 是当前聊天；显式其他聊天/等待呈现是接口声明，未验。`terminal.sessionId` 指自己的面板实体，也没有证据能和命令执行 ID 互换。CBA 不必复制跨会话 Agent 定位；先保证当前来源的用户路径。 |
| 标签身份 vs 版本 | V1 稳定 ID 取自真正登记：文件按路径复用，外部 Agent 快照按隐藏的物理规范路径身份，手选每次是新快照；网页按当前准确规范 URL、兼属当前窗口和会话复用，网页内导航可改变该标签下文档。记录差异按会话、轮、收到的精确差异复用。均不跨应用重启。 | Codex 原实测公共网页和文件页可并存，可按准确 tabId 切/reuse；关闭测试 HTTPS 后原本地页仍在。隐藏创建超时后有一张页，先读回再重试。不能由接口名字推断跨重启、并发排序或页面销毁承诺。 |
| 何时可用 | 同一打开回执同时记 `status/tab_id/reused/selected_tab_id/panel_visible`、每页 `content_state` 及网页当前 `operable`；隐藏文件/差异可能还没加载，后台浏览器可加载但不一定可操作，网页加载错误不意味着没有标签。当前文档是否可操作，仍要走动作专用校验。 | 参考接口 `queued` 不是就绪；焦点、页面加载、动作资格应分别读回。VS Code 文档区分 Agent 新开临时页与主动共享的用户页及 Cookie/登录资格，不能用它给 CBA 推导默认无审批或每次都问。 |

## 约束处置台账

以下的“建议改/退”不等于本次批准改动；无可靠来源的初设理由标作未证，不从作者推断。

| 约束、引入与当前路径 | 真实目的或仍可达例子 | 建议 |
| --- | --- | --- |
| 右栏壳/隔离：`ffbd3a6`；`b0a6972` 主动扩大回工作台网格；`c28924d` 自动窄藏；`ffbfed4` 取消 `isFocused()` 作为显示条件 | 宽→窄曾把自动分栏塞进 top-layer，按钮会占 Windows 系统标题带。[既有报告](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-right-workspace.md) 仅有用户原现场和 Mac/尺寸模拟。后续 Mac 原生窗口不聚焦、DOM 有焦点的拒显示已有红证。当前 [index.tsx:2071–2101](../../../desktop/src/renderer/index.tsx#L2071) 仍把所有 ≤750px 与 expanded 视为阻挡，即使面板已开。`RightWorkspace` 的 `showModal`/选中后焦点策略仍需验证，不能直接把 guard 删除。 | 保留不抢系统/输入焦点、真实可见与宿主遮挡、缩窄不停止任务。拆“允许已有容器切换”与“允许新开/扩大”，单独验窗口标题带及真焦点；设置、审批、其他会话不绕过。 |
| 页面地址与表现：`4b0b90f` 回环沙箱；`c1dfe83` 公网 HTTPS；`d584217` 文件列表/只读预览；`9e76f1b` typed open；`bb97683` 添授权绝对文件 | [Rust `Target/safe_url`](../../../src/desktop_display.rs#L124) 不接 `file://`，Agent 经两道 [HTTP 地址检查](../../../desktop/src/main/browser-preview-url.ts#L79)；手动浏览器地址本身也只有网络两区。[文件宿主](../../../desktop/src/main/workspace-files.ts#L277) 只用严格 UTF-8/受限图片；普通 Markdown 安全渲染，HTML 源码，外部 Markdown/HTML 一律源码。外部路径即使已批准也不能得到浏览器页面，相对资源没有发生读取。 | 保留源码模式、行号和源文件载体；建议明确增加页面表示（接口如何携带路径/地址待定），禁止自动因扩展名把 `file+line` 改网页或页面失败静默回源码。具体脚本、资源根、刷新、网络和协议不是由源码预览限制或本次审计决定。 |
| Manual `+ 外部文件` picker：`d21a955`；授权直开：`bb97683` | picker 是用户从 UI 主动点选的原生能力，当前没有模型路径参数，带文件选择过滤；不会让模型读文件。**不是 Agent 的必经门**。Agent 路径 `[绝对文件] → Rust 真实桌面任务/版本 → 原路径和实际句柄 allow/deny → bounded snapshot → 私有展示`，不从词面、命令输出或别的审批推授权。相对源码路径不等价于宽泛绝对读取。 | 保留明确手动入口，不重复要求已被受管策略合法判定的 Agent 任务点 picker。页面加载如果会另读相关资源，必须证明那些读取的范围，不以首文件获准等同目录或主动执行获准。 |
| 展示任务路由：`18b1a68` 的浏览器绑定；`24bc8df` 给 workspace；`bb97683` 给 Agent 外部快照 | [main 在有效 UI/writer 后建 owner](../../../desktop/src/main/index.ts#L394)，desktop `Start` [会做同主进程的项目/工作台/owner/binding 登记](../../../desktop/src/main/index.ts#L1287)，失路由不终止普通聊天。binding 并非只记网页授权，它握真实 `connection/inputId/turn/expectedThread/scope`；`taskScope` 检查后授予纯展示正文转运。[主进程路由](../../../desktop/src/main/desktop-display.ts#L315) 亦独立核请求时效、writer/scope、同源 `task_input_id`。合成复现：同一 active writer/手动输入但缺 browser scope，源码可 offer，workspace query 和外部快照均 `client_unavailable`，恢复 route 立即可 offer。 | **保留证据，迁所有者是建议。** 让现有主进程 workbench/connection 接纳的真实手动 Start 产生同一个可信来源句柄，展示和浏览器消费它；浏览器保 `stop/lease/origin` 自己的权威。不新增审批或第二套会话。不能删掉 route 只相信 renderer 字符串或给 detached STDIO、TUI、自动任务、子代理开门。最小替代需覆盖真实 GUI Start 成功/失败、过期/重放/取消、窗口文档更新、后台同源、不同 session、仅浏览器失败时文件仍可用。 |
| 地址/权限/动作：`6185086` 初期单页预授权，`25ad4c8` 来源候选，`d045231` 直接导航，`18b1a68` 取消整轮 armed/计时/视图变化即撤销；`14b731d` 刷新/截图 | 用户已启动 Desktop 手动任务不再找批准按钮。**手动可打开、Agent 可打开、Agent 可操作、Agent 可截图是四套事实。** 手动公网 HTTPS 可有正常查询字符串；Agent 新开/某些动作全拒 query，路径命中 `settings/download/api/session` 等字词也拒，导致普通 `/docs/settings` 亦不可 Agent 直接展示，具体真实站例未复验。回环必须是该会话手动打开过的合规 origin 或本轮原始用户消息的明确 URL；模型猜端口、工具写出的字符串不是授权。既有操作保同 origin、用户 Stop、权限/窗口隔离；截图另要求实际 Guest 可见、请求/模型资格，不存在“隐藏就偷切页”。 | 保留权限来源、定向作用域、停止、不可读原因与防越权；把文本路径/查询 heuristics 从实际资格测试分列，不拿它证明匿名，也不要简单全删。对真实正常查询/命名的开发路由等分别校准“只向用户呈现”和“能自动操作”的需要；旧 pre-arm/整轮 TTL 不是现行，不复活。 |
| 额度/并发：`d045231` 每轮 Web 打开 4 次；`25ad4c8` 浏览器列表回读有界；`24bc8df` query 64 tab；`9e76f1b` 4 秒工具和主端活动 8 个、约 2.4 秒 | [BrowserControl](../../../desktop/src/main/browser-control.ts#L288) 在 [openForTask](../../../desktop/src/main/browser-preview.ts#L692) 判复用/尚未派发前加计数，真实达到 5 次常被 `client_unavailable` 泛化。整个应用同时一个 opening/refresh/当前 lease 有真实共享通道关联，不能由复用问题推翻；浏览器候选最多回 12 条（无截断标记，显式已知 ID 可另查），工作区最多回首 64 条（有 truncated 但无分页）。未找到数值依据或真实资源规模证据。 | 调整：纯复用/展示与额度/网络派发分离，真实资源/并发限制用可读原因；如要调整数值先记录实际容量。先修复泛化、截断的回读可恢复性，不等同取消所有限额。 |
| 文件/差异的初设资源限额：`d584217` 目录 400、扫 6400 entries/240 dirs/24结果，文本 256 KiB、常见图 5 MiB；`d21a955` 每 workbench 合计 8 个外部快照；`bb97683` Agent PNG/JPEG 受限解码，`9e76f1b` 记录差异在最近 512 条里找精确匹配且单个结果 32 KiB | 这些约束仍可达。相同目录中的有效候选可能不在首批；任一会话全局第 9 个外部快照会 `snapshot_limit`。一个完全普通的大日志作为源码会只报体积，不能把该限额搬到任意网页之上。工作树 Git 读有超时/体积/外部驱动限制；记录差异必须证明“此轮这个事实”，不能用当前 Git 状态重建。尚未见 8、256 KiB、512 三个数的生产压力度量。 | 至少保持有界读取、明确不支持与超限、原有源码先不改；建议用真实样本评估窗口全局限、可恢复的分页或显式流式等选项。对 review 保留真实性、Git 禁外部执行和根内入口；无证不要开放回滚/索引/Agent PTY。 |
| 回执与可见路径：`9e76f1b` V0 简写；`24bc8df` 切到结构化；`6d1a77c` 文件源码行；`bb97683` 外部快照读回 | 现行 [renderer](../../../desktop/src/renderer/index.tsx#L2143) 返回状态对象，不再默认 `content_loaded:false`；Rust 和 Main 仍有旧变体，`displayed` 在手写私有 STDIO fixture 中可触发，未见现行 Renderer 成功生产者，老 workflow fixture 还断言已退的 `browser_navigation_started`。`browser_stopped` / `browser_route_unmatched` 为当前真实失败，不能一起删。Agent query 及可见标签都是 `Browser N`、browser list 仅 origin（同 origin 两路难分）；Host 可拿实际网页状态，不等于标题或 URL 都可不加审查走向模型。相对文件可 `open(file,line)`，同一个 tab 按 ID `activate(line)` 目前只支持外部文本，不应泛化保证命中行。 | 缩短双轨：先迁旧 fixture/readback，再决定旧直接 STDIO 成功字串是否受支持，别删当前失败；为页签提供必要的人类可区分描述并按数据转义、最小化（避免拷出敏感 URL）。清晰区分申请展示、实际呈现、未载入、行定位结果、错误与动作是否可接管。 |

终端、首页、文件树只向现行 workspace 工具列元信息。人类主动关闭终端会结束其所附会话，Agent 不应拿统一 `close_tab` 默默终止任务；已有浏览器 close 先结束 Guest，再改标签状态。本次未发现需要把右栏标签模型重写成新平台。

## 下一步需要用户选定，而非本次替用户决定

- **页面模式要服务谁。** 只为用户读报告；真实前端交互预览；还是两个入口各自承诺。单文件报告、项目内有相对 CSS/图片/字体的应用、已有本机开发服务器三个样本不可互相替代。决定脚本与资源前，对样本明确期望：能否运行、是否联网、是否打开链接、是否能被 Agent 观察或操作、允许哪类文件和如何更新；不存在从“能显示”直接推出“允许 Agent 自动化”的关系。
- **展示和已有用户页面。** 保留手动需要时主动分享/明确切换的语义选择；对已由用户打开的可见右栏，只切标签是否可以；对其他会话/未开窄框不默认唤起。选择缺失或失败时的反馈，不用焦点表象代替呈现证明。
- **落地先隔离事实，后选技术。** 复用现有可信任务、工作台 tab owner、受管文件读取与既有 web Guest 隔离；避免原始 `file://` 直接进入已有特权窗口，避免随意加全目录服务、把 UI 主进程当成任意文件读者。Electron 官方 [Security](https://www.electronjs.org/docs/latest/tutorial/security) 与 [protocol](https://www.electronjs.org/docs/latest/api/protocol) 支持独立沙箱和受控协议的候选，但不规定 CBA 用哪种形式。Microsoft 的可选 [Live Preview 扩展](https://github.com/microsoft/vscode-livepreview#workspace-less-previewing) 提供本机服务或不在工作区的显示，会有相对根差异；它不是 VS Code 原生页签的内部实现，也不是 CBA 放权的理由。根据选中的场景再比较独立受限页面、用户启动的开发服务或其他机制；本次不先定静态、同目录、禁脚本或自定义协议。

## 此次证据和待验

- 基线已有[原生 V1](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-workspace-lifecycle.md)、[外部文件](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-workspace-external-file.md)、[Browser V3](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-browser-v3.md)、[右栏/窄窗](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/capabilities/evidence/desktop-right-workspace.md) 的隔离 Mac Electron/Rust 证据，各自保留其当时覆盖；不是此次新做原生测试。
- 本次用 Node 执行现有 `desktop/test/browser-control.test.mjs` 和 `desktop/test/desktop-display.test.mjs`，21/21。另用合成 owner/context 执行原版 BrowserControl 和 BrowserPreviews 的复用分支（仅代入已经存在的 Guest 元数据，Electron 构造器若被调用即失败），实得四次同 ID 复用，第五次 `client_unavailable`，下一轮同 ID 恢复。另用原版 DesktopDisplayOwner 证明“合法输入同 identity，失浏览器 scope → 相对文件可 offer／workspace 与外部拒绝；给回 scope 后可 offer”。未启动实际 GUI、未联网、未读用户文件/账户；不把合成证据当作用户实际重现。
- 下一轮要验证：真 GUI 源任务与失 route、页/源码本地同原件、适用的相对资源与拒绝、横向/窄窗/展开、后台标签留在原会话、打开未完成/内容失败/不可操作的真实回执、关页不影响别页和 PTY。Windows 原生系统栏、焦点、本地路径形式和 Codex 原网页是否执行脚本/访问跨目录资源均未经本审计独立验证。
