# CBA 桌面核心非功能性重构前分析

- **基线提交**：`master` @ `51336f4`（2026-12-07）
- **分析范围**：`desktop/src/renderer/index.tsx`、`desktop/src/main/browser-preview.ts`、`src/desktop_display.rs` 及直接上下游跨进程边界
- **目标读者**：后续负责执行非功能性结构拆解的 Agent。本文只描述当前源码事实、职责边界、跨层契约与并行修改约束；**本次重构原则上不改变任何可观察行为、Wire 协议与安全边界**。

---

## 1. 体量与现状总览

| 文件 | 实际行数 | 周边已拆出模块 | 当前核心臃肿点 |
| --- | ---: | --- | --- |
| `desktop/src/renderer/index.tsx` | **6365** | `ModelManagement.tsx`、`McpSettingsPane.tsx`、`RightWorkspace.tsx`、`session.ts`、`WorkspaceFiles.tsx`、`SettingsPane.tsx`、`ComposerToolbar.tsx`、`WorkbenchNav.tsx`、`parts.tsx`、`ImageAttachments.tsx`、`EditSentMessage.tsx`、`composer-delivery.ts`、`workbench-display.ts`、`image-draft-owner.ts` 等 | **最大瓶颈**：零 `export`，仅含 `Conversation`（1684 行、~75 props）与 `App`（4323 行、~40 个状态/并发锁/回调桥接 ref）两大巨型组件 |
| `desktop/src/main/browser-preview.ts` | **1082** | `browser-preview-url.ts`（183 行）、`browser-control.ts`（842 行）、`browser-control-dom.ts`（547 行）、`local-page-preview.ts`（596 行） | `attach()`（345 行，混合网络拦截+事件+加固）、`agentTarget()`（225 行）、`openForTask()`（113 行） |
| `src/desktop_display.rs` | **1092** | `src/desktop_display/external_file.rs`（655 行）、`src/desktop_display/local_page.rs`（726 行） | 协议类型、ToolSpec 投影、Workspace/Browser/Display 调度、历史 diff 提取与 277 行单测混在同一文件 |

---

## 2. 实际职责分布（按源码行号）

### 2.1 `desktop/src/renderer/index.tsx`（6365 行）

| 区块 | 行号 | 行数 | 实际职责 |
| --- | --- | ---: | --- |
| 1. 导入与样式 | `L1–L165` | 165 | 40+ 兄弟模块、`../shared` 类型、CSS 样式 |
| 2. 顶层类型与纯工具 | `L167–L356` | 190 | `View`/`DraftChange`/`QueuedDraft`/`ArchiveFailure`、`withDraft`、`apiError`、`useLive`、`sessionReleaseState`、`notificationNavigationBlockers`、`cssTheme`、`transcriptSelection`/`captureTranscriptAnchor`、`removeQueuedLabel`/`conversationTitle` |
| 3. `Conversation` 组件 | `L358–L2041` | 1684 | 约 75 个 props；含本地 state/ref、权限拉取、`useConversationFind`、`renderItem`（`L694–L840`）、4 个 DOM 副作用（聚焦/滚动锚定/`ResizeObserver`/选区保护，`L841–L896`）、`stop`/`send`/`answer`/`beginReference`、头部（`L1048–L1164`）、时间线与空态（`L1165–L1454`）、上下文提示与待发队列（`L1455–L1684`）、`<form className="composer">`（`L1685–L2041`） |
| 4. `App` 状态与 ref 声明簇 | `L2042–L2231` | 190 | `useImageDraftOwner`、`ShellUI` 持久化链（`ui`/`uiCurrent`/`uiLoaded`/`saveTail`/`deb`）、`views`/`pages`/`projects`、弹窗/抽屉互斥状态、~25 个并发锁与 epoch ref |
| 5. 右侧工作区与 Agent 展示协调 | `L2232–L2596` | 365 | `useRightWorkspace`、`useDrawerFocus`、`onBrowserControl`、`restoreRightFocus`、`useWorkbenchDisplay`、238 行的 `presentDisplay.current`（`L2359–L2596`） |
| 6. 弹窗守卫、持久化与编辑/目录同步 | `L2597–L3158` | 562 | `setLocal`（180ms 防抖 + `saveTail`）与 `persistDelivery`（立即落盘，`L2718–L2737`）、`editDraft`、`settleSentEdit`/`syncCommittedEdit`/`onEditReceipt`、项目/会话分页与目录轮询 `synchronizeCatalog` |
| 7. 窗口级单次 IPC 订阅与冷启动水合 | `L3159–L3529` | 371 | 303 行 `useEffect([], ...)`（`L3159–L3461`）：一次性挂载 `onNotificationOpen`、全局 IME 捕获、`api.onFrame` 事件总分发、`onBadge`、`onDesktopDisplay`、冷启动 `readUI`+`projects()` 水合、`onBeforeClose`、`pagehide`；随后主题/字号与 4s 目录轮询 |
| 8. 设置路由、历史读取、执行与释放 | `L3530–L4440` | 911 | `openSettings`/`closeSettings`（含焦点恢复）、`openHistorical`/`previous`、`changeWorkingModel`/`changeComposerPermission`、`prepareDraftImages`、`commitSentEdit`、`execute`（`L4174–L4356`）、`releaseView`/`release` |
| 9. 队列、插话与命令续传状态机 | `L4441–L4879` | 439 | `submitQueued`、`ackCompact.current`、`dispatch.current`、`resumeCommands.current`、`onTerminal.current`（含取消后单次 steer 抢救）、`enqueue`/`unqueue`/`promoteQueued`/`reconcileQueued`/`manualQueue` |
| 10. 侧栏元数据与通知导航守卫 | `L4880–L5353` | 474 | `rename`/`archiveAction`/`confirmRemove`/`beginConversationFork`/`sideRows`/`goRow`、原生通知点击延迟导航 `useEffect` + `MutationObserver`（`L5262–L5350`） |
| 11. `App` 顶层 JSX 装配 | `L5354–L6365` | 1012 | `workbench`、`WorkbenchNav`、`Conversation` 传参（338 行 `L5538–L5875`）、`RightWorkspace`、Toast、各类模态框、`SettingsPane`（含 `ModelManagement.accepted` 投影 `L6220–L6270`）、`createRoot` |

**核心耦合特征**：
- 单次 `useEffect(..., [])` 订阅通过 **7 个每次 render 覆写 `.current` 的回调桥接 ref**（`presentDisplay`、`onEditReceipt`、`synchronizeCatalog`、`ackCompact`、`dispatch`、`resumeCommands`、`onTerminal`）和 `uiCurrent`/`viewRefs`/`pageRefs` 绕过闭包陈旧。
- 源码无任何 `export`（仅被 `desktop/scripts/build.mjs:50` 作为入口），但 **15 个 `desktop/src/renderer/*-check.mjs`** 与内部 `querySelector` 强依赖 DOM 选择器与 `data-*` 属性。

---

### 2.2 `desktop/src/main/browser-preview.ts`（1082 行）

| 区块 | 行号 | 行数 | 实际职责 |
| --- | --- | ---: | --- |
| 1. 导入与地址规范化 | `L1–L45` | 45 | `DocumentLoad`、`documentURL()`（去 hash）、`readAddress()`（同 zone + 同 origin） |
| 2. `Guest` 结构与公网 DNS 解析器 | `L47–L114` | 68 | `Guest` 安全运行态字段；`publicPreviewResolver`（按 Session 去重调用 `profile.resolveHost` + `publicPreviewIP` + 本机网卡 `BlockList`）；`Preview` 标签模型 |
| 3. `BrowserPreviews` 初始化与 `open()` | `L116–L142` | 27 | `tabs` Map、`active`、`readonly control = new BrowserControl()`；`open()` 仅建元数据 |
| 4. `attach(tab, zone)` | `L144–L488` | 345 | 临时无缓存分区 + `setProxy({ mode: "direct" })` + 全权限拒绝；`webRequest` 三阶段拦截（`onBeforeRequest` 控制边界/GET-only/zone/捕获回收/私网 DNS，`onBeforeSendHeaders` 私有头污点与 `readNavigation` 阻断，`onHeadersReceived` 响应头污点/2xx `mainDocument` HTTP 事实/`Permissions-Policy` & `X-DNS-Prefetch-Control: off`）；沙箱 `WebContentsView` 与 `will-download`/`will-frame-navigate`/`will-redirect`/`login`/`before-input-event`/`did-*`/`render-process-gone` 事件 |
| 5. 状态投影与查询适配 | `L490–L545` | 56 | `emit()`、`patch()`、`get()`、`workspaceState()`、`agentTargets()` |
| 6. `agentTarget(tab)` | `L547–L771` | 225 | `ordinaryDocument()`（GET + HTML + revision/URL 匹配 + `!privateTraffic` + 空闲）、`refreshDocument()`（用 `loadURL` 禁 `reload` 防重放 POST + 350ms fragment 恢复）、`ordinaryPublicDocument()`、`captureSource`/`captureCurrent`、`captureViewport()`（`stayHidden: true`、面积 `<= 1.5M`、像素 `<= 6M`、按 `[1024,768,512,384]` 压缩至 `<= 88 KiB`）、`navigatePublic()` |
| 7. `openForTask()` | `L773–L885` | 113 | Agent `open_in_cba(kind=web)` 入口：精确 URL 复用（不扣预算、不授 `captureSource`）vs 新开隔离 Guest（签发 local-only `captureSource`、监听 `grant.signal` 串联 `guest.direct` 与 `wc.stop()`） |
| 8. 手动导航、几何同步与销毁 | `L887–L1081` | 195 | `navigate()`（清控制租约与 `captureSource`、跨 zone 重建分区）；`present()`/`hidePresented()`/`syncVisibility()`（按 `zoomFactor` 缩放并裁剪到窗口内容区，隐藏时调 `control.hidden`）；`close()`/`removeProject()`/`drain()`/`detach()`（`wc.once("destroyed")` 后清监听与存储） |

---

### 2.3 `src/desktop_display.rs`（1092 行）

| 区块 | 行号 | 行数 | 实际职责 |
| --- | --- | ---: | --- |
| 1. 工具名常量与请求级边界 | `L1–L22` | 22 | `open_in_cba`、`workspace_control`、`browser_control`、`is_request_local_name()` |
| 2. 通道句柄与跨进程回执类型 | `L24–L85` | 62 | `DisplayClient`、`REQUEST_LIMIT = 8`、`DEADLINE = 4s`、`DesktopDisplay`、`DesktopRequest`、`DisplayOutcome`、`DesktopReply`、`DesktopCapturePng`（脱敏 `Debug`） |
| 3. 工具入参协议与校验 | `L87–L216` | 130 | `BrowserAction`/`ScrollDirection`/`Target`/`ManagedPreview`/`Presentation`/`WorkspaceAction` 及 `valid()`（`deny_unknown_fields`） |
| 4. 生命周期门禁与 ToolSpec 投影 | `L218–L326` | 109 | `channel`/`enable*`/`set_manual_input_with_image_capability`/`can_capture`；按当轮能力动态生成 `spec()`/`browser_spec()`/`workspace_spec()` |
| 5. Workspace / Browser 调度 | `L327–L408` | 82 | `prepare_workspace()`、`prepare_browser()`（`mpsc::try_send` + `oneshot` + `cancel`/`DEADLINE` `select!`） |
| 6. `open_in_cba` 核心管线 | `L410–L680` | 271 | `prepare()`、`prepare_target()`：身份与权限/审批版本闭包捕获、`spawn_blocking` 调用 `external_file::snapshot` / `local_page::prepare` / 相对路径 `canonicalize` + `can_read` 检查、回执映射（含 64KiB 限长与最小化窗口特判） |
| 7. 辅助函数与 PNG/Diff 处理 | `L682–L814` | 133 | `request_expiry`、`browser_result`（`VerifiedMcpImage::from_mcp("image/png", ...)` 挂入瞬态 `ToolResult`、非截图限 12KiB）、`safe_path`/`safe_url`、`recorded_diff()`（仅认当前 `(thread, session, turn)` 且 ≤32768 字节） |
| 8. 单元测试 | `L816–L1092` | 277 | `mod tests` |

---

## 3. 跨层数据流

```mermaid
flowchart LR
    subgraph Rust["Rust 控制面 (app-server)"]
        DD["desktop_display.rs<br/>open_in_cba / workspace_control / browser_control"]
        SRV["app_server/server.rs<br/>display_pending (cap=8, tag task_input_id)"]
    end

    subgraph Main["Electron Main"]
        MI["main/index.ts<br/>事件分流 / 面板互斥"]
        DDO["desktop-display.ts<br/>强校验 / 2.4s 超时 / enrich"]
        BC["browser-control.ts<br/>V1-V3 租约 / 2.6s 超时"]
        BP["browser-preview.ts<br/>Guest 安全围栏 / <=88KiB 截图"]
    end

    subgraph Ren["React Renderer"]
        IDX["renderer/index.tsx<br/>useEffect([]) 单次订阅 / presentDisplay"]
        RW["RightWorkspace & BrowserPreview.tsx<br/>标签 / bounds / 控制条"]
    end

    DD -->|"mpsc(8) + oneshot"| SRV
    SRV -->|"desktop_display_request"| MI
    MI --> DDO -->|"cba:desktop-display"| IDX
    IDX -->|"desktopDisplayOpenWeb / LocalPage"| MI
    MI --> BP
    IDX -->|"acknowledge"| DDO -->|"DesktopDisplayReply"| SRV

    SRV -->|"desktop_browser_request (拦截不发Renderer)"| MI
    MI --> BC --> BP
    BP -->|"receipt + capture_png (不经Renderer)"| BC -->|"DesktopBrowserReply"| SRV

    RW <-->|"bounds / navigate / escape / status"| MI
```

---

## 4. 跨进程冻结契约（非功能性重构红线）

以下契约在 Rust 与 Electron 两端存在对称硬编码，**本次非功能性重构必须显式冻结，不得在拆分过程中顺手改动**：

1. **STDIO Wire 信封与命令**（`src/app_server_client/wire.rs`、`src/app_server/server.rs`、`desktop/src/main/live-notice.ts`、`desktop/src/main/index.ts`）：
   - 握手能力键：`desktopDisplay`、`desktopBrowserControl`。
   - 方法名：`enable_desktop_display`、`desktop_display_reply`、`desktop_browser_reply`。
   - 事件类型：`desktop_display_request`、`desktop_browser_request`，公共字段 `thread`/`session`/`turn`/`call`/`request_id`/`expires_at_ms`/`task_input_id`。
   - `local_page.rs` 的 `MAX_TARGET_JSON_BYTES = wire::MAX_FRAME - 8 * 1024`。
2. **强校验 Schema 与字面量**：
   - `DisplayOutcome` 9 个变体名；`BrowserPreviewState["problem"]` 12 个字面量。
   - `external_file` / `local_page` 的 `snapshot_id`（64 位 hex）、`preview` 字节上限与 `Buffer.byteLength(text) === size` 精确校验；`workspace` 动作键数量精确校验；`BrowserAction`/`Target`/`WorkspaceAction` 的 `deny_unknown_fields`。
3. **成败判定与特判**：
   - `WorkspaceReceipt` 64KiB 限长，以及 Rust 对最小化窗口 `status == "not_presented" && presentation_pending == true && panel_visible == false && presentation_reason == "window_not_visible" && !tab_id.is_empty()` 的成功特判（`desktop_display.rs:629-643`）。
   - 浏览器回执成功 `status` 白名单（`observed`/`action_issued`/`listed`/`refresh_ready`/`captured`）、12KiB 文本上限、`capture_png` 顶层私有字段传输与 **88 KiB** PNG 预算上限。
4. **并发、超时与单调 ID**：
   - 并发上限 **8**（`desktop_display.rs`、`server.rs`、`desktop-display.ts` 三处同步）。
   - 超时嵌套：Rust `4000ms` > Electron `desktop-display.ts` `2400ms` / `browser-control.ts` `2600ms`。
   - `request_id` 严格单调递增（Electron 依赖其做滑动窗口去重与乱序丢弃）及 `(request_id, is_browser)` 双键通道隔离。
5. **Renderer DOM 选择器契约**：
   - 保留 `index.tsx` 内全部 **22+ 个 `data-testid`** 与功能性 `data-*` 属性（`data-transcript-entry`、`data-conversation-find-row`/`active`/`data-find-open`、`data-steer-row`、`data-session-release`、`data-phase`/`data-state`/`data-theme` 等）以及被 `notificationNavigationBlockers` / 焦点恢复 `querySelector` 依赖的选择器。

---

## 5. 并行修改边界与分阶段拆解建议

### 第一阶段：可完全并行推进（3 条线互不冲突）

| 并行线 | 目标文件 | 建议拆出子模块 | 必须守住的局部边界 |
| --- | --- | --- | --- |
| **线 1：Rust 内部拆分** | `src/desktop_display.rs` | `desktop_display/protocol.rs`（类型+`valid()`+`safe_path`/`safe_url`）、`desktop_display/spec.rs`（ToolSpec 投影）、`desktop_display/browser.rs`（browser 调度+PNG 媒体回执）、`desktop_display/turn_diff.rs`（`recorded_diff`），单测随模块下沉 | 保持 `DesktopDisplay` 对外公开 API、`DisplayOutcome`/`DesktopReply`/`DesktopCapturePng` 序列化格式与错误码 100% 不变 |
| **线 2：Electron Main 内部拆分** | `desktop/src/main/browser-preview.ts` | `browser-preview-session.ts`（DNS 解析器/响应头重写/私密头判定/静态安全配置）、`browser-preview-capture.ts`（`<= 88 KiB` 视口截图编码）、`browser-preview-layout.ts`（`zoomFactor` 缩放与 clamp 纯计算）、`browser-preview-agent.ts`（`agentTarget` + `openForTask`） | 保持 `BrowserPreviews` 公开方法签名；`webRequest` 与 `WebContents` 导航事件**必须同步共享同一个可变 `GuestSecurityState`**（不可改异步解耦）；保持 `BrowserTarget.current` 可被 `main/index.ts:1362,1690` 原地覆写 |
| **线 3：Renderer 外围纯剥离** | `desktop/src/renderer/index.tsx` | 1）顶层纯工具与类型模块（`L167–L356`）；<br>2）`Conversation` 纯展示子组件：`ConversationHeader`、`ConversationWelcome`、`QueuedMessagesStrip`、`ComposerContextBanners`、`TranscriptEntry`；<br>3）`sideRows` 纯投影与 `ModelManagement.accepted` 投影函数 | 保持所有 DOM 结构、`data-testid`、`data-*` 属性及 CSS 类名原样不变 |

### 第二阶段：必须单线串行切片（禁止多代理并行修改）

`renderer/index.tsx` 中 `App` 的 **5 个高冲突枢纽**共享 `uiCurrent`、`viewRefs` 和 30+ 并发 ref，必须由**单一写者按切片逐个抽离为 custom hooks**，每片独立验证后再进下一片：
1. `useDesktopDisplayCoordinator`（`presentDisplay.current` + `RightWorkspace`/`workbench-display` 协调）
2. `useCatalogSync`（目录分页、4s 轮询、项目增删与 epoch 保护）
3. `useExecutionAndEditLifecycle`（`execute`/`commitSentEdit`/`syncCommittedEdit`/`release`）
4. `useQueueAndSteer`（队列/Steer/命令续传/`onTerminal` 状态机）
5. `Conversation.tsx` 整体迁出（分组整理 75 个 props）+ 窗口级 `useEffect([], ...)` 总线瘦身

---

## 6. 隐性雷区清单（重构验收必查）

1. **`ShellUI` 持久化顺序**：`persistDelivery` 必须先取消 `setLocal` 的 180ms `deb` 再串行接到 `saveTail` 之后，且在 `api.send`/`steer`/`compact`/`fork` 前 `await` 完成；`uiLoaded.current === false` 时绝不写盘。
2. **新对话首次获得 `threadId` 的原子迁移**：`onFrame` 在 `!old.thread && next.thread` 时将 `new:<pid>` 下的 `drafts`/`draftSkills`/`pendingInputs` 迁至 `<pid>:<tid>`；拆 hook 时草稿不可脱离 `uiCurrent`。
3. **零依赖单次窗口级 IPC 订阅**：`useEffect(..., [])` 不可变成带依赖的 effect，否则重订 `api.onFrame`/`onDesktopDisplay` 会丢帧或重复处理 `input_recorded`/`onTerminal`。
4. **滚动锚定、选区保护与焦点恢复**：`Conversation` 依赖 `key={visibleView?.key || "empty"}` 重置内部状态；`beforeLoad` 必须在 `useLayoutEffect` 按 `[data-transcript-entry]` 补位；`stop` 按钮的 `event?.preventDefault()` 防止瞬时 terminal 将 Stop 切回 Submit 造成误发。
5. **`main/index.ts` 原地覆写 `BrowserTarget.current`**：`main/index.ts:1362-1365, 1690-1697` 直接覆写 `agentTargets()` 返回元素的 `current` 属性，封装时不可冻结或返回丢弃引用的副本。
6. **`present(id, null, false)` 的归属保护**：仅当 `this.active === tab` 时才隐藏 Guest（`browser-preview.ts:975-982`），防止卸载中的旧面板误隐藏已切换的新标签。

---

## 7. 推荐验证范围（按改动面最小化执行）

- **Rust 线**：`cargo fmt` + `cargo test --locked --lib desktop_display`（及涉及 `desktop_display` 的精准测试），完成后补 `cargo check --locked -p codebase-agent --bins --lib`。
- **Electron Main 线**：`desktop/` 下 `npm run typecheck`、`npm run test:shell`、`node --test test/browser-control.test.mjs`，以及为抽出的纯函数补充单测；收口时跑 `desktop/test/e2e/browser-*.mjs` 与 `desktop-browser-*.mjs`。
- **Renderer 线**：`desktop/` 下 `npm run typecheck`、`npm run build`，按切片跑对应的 `desktop/src/renderer/*-check.mjs`（如 `continuity-check.mjs`、`composer-controls-check.mjs`、`conversation-find-check.mjs`、`browser-check.mjs`、`thread-catalog-check.mjs`、`model-management-check.mjs`）。
