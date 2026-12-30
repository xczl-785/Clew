# Desktop 的责任边界

```
React renderer (view, draft, focus)
       │ constrained, local IPC
       ▼
Electron main (known project IDs, active child per session, release)
       ├ local Rust stdio app-server → application host → existing agent + append-only thread
       ├ short-lived Rust desktop-data → bounded read-only views / existing rename and version-checked settings
       └ fixed local Git operations → selected workspace review / existing independent worktrees
```

CLI/TUI 仍走原有入口，不依赖 Electron。单写锁与持久化由 Rust 持有，主进程的运行表仅是投影。草稿和主题由桌面自身管理；历史、模型凭据、权限决议不会迁移成浏览器真理源。读取历史与新建/恢复执行分开，避免仅翻看时获取排他权。多个有权选择同一仓库的会话并不自动隔离文件，可选择已存在的独立工作树。Electron main 从匹配构建产物启动 sidecar，不新增网络服务。

跨进程历史使用 `desktop/src/shared.ts` 的记录与 `transcript-facts.ts` 的活动、审批回执和补丁事实，不引用 renderer。实时工具结果和恢复的历史分别由 renderer 的 `patchView`、`historyItem` 投影成界面；折叠、标签和工作区展现仍由 renderer 负责，不成为记录或审批的权威。`npm run test:shell` 检查共享模块、main 与 preload 的 TypeScript 依赖图。


Renderer 装配仍按窗口拥有一次事件订阅、原会话/写端映射、ShellUI 的持久顺序与当前布局意图，不按选中会话重新创建投递所有者。 `image-draft-owner` 在同一个窗口挂载下管理图片准备顺序、暂存键回收与按真实输入回执移除；`ImageDrafts` 仍是图片草稿的唯一内存事实，历史查看器独立，草稿不变成 ShellUI 持久数据。`workbench-display` 只从最新布局、遮挡与实际 DOM 投影是否已展示，并读回现有工作区的真标签；来源会话/任务校验和展示动作仍由既有入口安排，宿主继续判授权，`RightWorkspace` 仍独占标签与选中状态。两个切面不复制运行态或新增状态库。

桌面核心拆分后的维护入口：

| 所有者 | 责任与不做事项 |
| --- | --- |
| `renderer/index.tsx` → `App.tsx` / `Conversation.tsx` | 入口只挂载应用与固定样式顺序；应用壳持有会话切换、草稿、通知与工作区，对话视图持有局部交互与焦点回报。 |
| `renderer/ModelManagement.tsx` 与各模型设置面板 | 原管理器持有刷新、反馈、打开目标与退出阻塞；服务、目录、档案和可见性分别渲染，不拥有独立的配置提交。 |
| `main/workspace-file-routes.ts` | 工作区文件、审阅与该类搜索取消；统一 IPC 入口、窗口归属和项目/文档校验仍由 `main/index.ts` 装配。 |
| `main/browser-preview-presentation.ts` | 只计算视图边界与批注的对外投影；标签页、Guest、批注编辑和销毁仍由 `main/browser-preview.ts` 持有。 |
| `renderer/active-thread-catalog.ts` | 当前项目的会话目录读取、刷新与旧响应隔离；不另持久化会话事实。 |
| `renderer/shell-ui-persistence.ts` | ShellUI 草稿及界面状态的写入顺序；不成为 Thread 历史所有者。 |
| `renderer/delivery-coordinator.ts` | 绑定来源会话/连接的用户输入认领与投递协调；以真实记录回执确认，不从接纳推断模型已读。 |
| `renderer/workspace-presentation.ts` | 用户/工具请求的展现意图；与 `workbench-display` 回读的实际 DOM 可见性分开，仍由宿主判授权。 |
| `renderer/transcript-viewport.ts` | 对话局部滚动、跟随与阅读位置；不改执行顺序、输入或持久记录。 |
| `renderer/annotation-draft-owner.ts` | 窗口级来源浏览器/文档/批注版本投影、附加关系和真实 input ID 提交快照；正文与真实目标仍由 main 持有，不复制权限或建立新发送链。 |

批注的可信透明 `WebContentsView` 由 `main/browser-annotation-editor.ts` 与专用 preload 拥有，页面只绘制不可交互选框；`browser-preview.ts` 沿原控制权和截图资格执行，isolated DOM 保留真实 Element 身份。`BrowserAnnotationAttachment` 只向主进程请求编辑/删除；普通聊天提交复用既有图片暂存、Start/Steer/Queue 与 `delivery-coordinator` 真实回执，迟到清理同时核对文档及保存版本。`browser-annotation-delivery.ts` 只编码/校验用户内容，`SentBrowserAnnotations` 作可逆只读显示，既有历史图片仍由 `HistoryImages` 管理。

这些模块在 `desktop/src/` 下，入口组合既有 owner；不是新的并行状态库或另一套执行循环。

外部文件是 Agent 在当前合法手动任务中向来源会话展示的结果，不是手动浏览本机的入口。Rust 按已有宿主读取权限核真实绝对路径并准备有界快照；Electron main 通过原一次性私有展示请求转运，不再次读取外部文件。React 原有右侧工作区拥有来源会话及标签，用户可查看、切换或关闭，Agent 继续通过 `workspace_control` 管理；快照不进入模型回执或历史，也不产生新的文件或进程权限。项目内文件浏览仍走 Electron 的项目根路径验证。

V3 的刷新和截图仍属于原主进程 浏览器 Guest / 手动源会话路由。刷新依赖宿主记录的主文档 HTTP 事实，不依赖模型参数；截图不把像素发送给 renderer 或通用日志，独立的一次性 STDIO 回复跟随原调用，Rust 复用已验证的 PNG 与同轮 CallId 媒体投影。持久结果和模型实际收到的媒体是两件事；支持性由实际模型配置与现有管道判断。

[可观察规则](../../capabilities/desktop-local.md#行为规则) · [能力和验证](../../capabilities/desktop-local.md) · [项目范围](../archive/plans/cba-desktop-gui.md)

## Desktop UI 地基

`desktop/src/renderer/ui/index.ts` 是标准件统一入口，颜色、排版、尺寸及语义层级由 `styles/tokens.css` 定义；`styles/index.css` 将其映射为 Tailwind 工具类。构建与预览共用 `scripts/renderer-styles.mjs` 编译，不引入第二套渲染或状态所有者。Radix 管理浮层焦点与键盘语义；内部浮层 context 只让子 portal 继承父层级，避免 Select 被承载它的 Popover/Dialog 遮盖。

旧 29 个业务 CSS 已整文件删除，仅保留两份地基 CSS 与原第三方 xterm 样式（components layer）；语义与测试钩子不作为旧样式入口。check:ui-boundaries 拒绝新增业务 CSS、裸选择控件、硬编码颜色/层级，基线已清零，仅保留精确上下文容量数据圆环。常规浮层使用 Radix，承载活跃原生 Guest/PTY 的 RightWorkspace 通过 ui/Dialog.tsx 的最小 PersistentDialogSurface 保持同一个持久子树与原生 top-layer；不改变资源所有权和焦点策略。新增控件用标准件、图标用 lucide-react。标准件使用及开发验收入口见 [预览说明](../../desktop/preview/README.md#ui-标准件验收页)。
