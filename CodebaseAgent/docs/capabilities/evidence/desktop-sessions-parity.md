# 桌面会话、编辑与语言接入证据

## 范围与来源

以 `c87fa39` 为实现基线，按 2026-12-02 Desktop/TUI 对照清单中的会话与编辑组推进。永久删除复用 `ConversationCatalog` 持久化 owner/单写者锁，新增 archive-only 入口，不改变 TUI 原有删除模式。语言复用 `application_settings` owner、版本比较及系统探测。测试只在一次性 HOME/data/repo/linked-worktree 中运行，未读取用户会话或调用厂商模型。

## 已执行

- `cargo test --test conversation_catalog`：26 项通过。新增真实临时记录的归档删除、活写者、恢复后再确认、损坏标记保护；全标题（含展示截断之后）与首个提问检索；不匹配后续正文和其它项目；精确 1 MiB 边界及坏首提问标明覆盖不完整，空查询不读取原提问。
- `desktop/test/e2e/settings-preferences-dev.mjs --cli <本轮程序>`：既有 9 组真实 Electron/Rust 回归通过，涵盖 Enter/修饰键、多行、可信 Chromium composition 不误发、真实 steer/queue 身份、Stop 保草稿/队列、设置冷启动、只读打开归档/恢复。该旧脚本原来漏复制应用 icon assets 导致首窗口未创建；仅补 staging 资源拷贝后正常运行，不改产品加载或绕过确认。
- `desktop/npm run typecheck`、`npm run build`、`npm run test:shell`（25 项）、`node --test test/i18n.test.mjs test/settings-search.test.mjs`（4 项）通过；未知或原型键（例如 `constructor`）逐字保留，不会误作作者文案。
- `desktop/test/e2e/desktop-sessions-parity-check.mjs --cli <本轮生产Rust程序>`：真实 macOS Electron、正常 preload/IPC、同版 Rust desktop-data/app-server、回环模型。真实 CLI 先创建两项目的隔离会话，再从桌面操作：
  - 改名后仍能从最初提问找到同一项目/ID；搜索不把另一项目混入；归档取消不删除、恢复仍保留原 ID、只有归档页有删除入口，明确确认才删除。
  - 英文二次确认有英文正文、Cancel/Delete permanently；项目名/ID保持原值，默认焦点为取消。
  - 三种语言立即切换，退出整个 Electron 后再次启动读取同一偏好。直接 Rust 查询验证环境启动覆盖、显式当前选择、CAS、损坏/未来偏好文件保持逐字不变；设置冲突从可见“重新读取”路径恢复。
  - 用户最终决定取消所有长粘贴折叠。恢复唯一原生 textarea；多次混合长粘贴保留前后原文和字面 `[Pasted #1]`，原生撤销、设置返回和受控 composition 不误发；Enter 向回环发送完整 Unicode 原文一次，未出现折叠控件或占位符。
  - 英语快捷键名称检索、工作区目录事实显示通过。680px 英文通用设置不产生文档横向溢出；宽窗三语/窄窗与原生长文本输入截图随本次交付保留。

运行时显式设置 `CBA_QA_TMPDIR` 为本任务临时根；程序 staging 使用当前 `dist`/assets 和明确 `--cli`，不安装、不改日常服务。fixture 只为旧中文选择器在独立 HOME 写 `settings.json`；产品启动回退没有因此改变。

## 边界与未验证

- 真实 macOS Electron 不等于 Windows 原生已验。Windows 系统按钮/语言环境/输入法等待对应平台验收。
- 粘贴测试使用浏览器 ClipboardEvent 和原生编辑插入/撤销路径，不读写用户系统剪贴板；没有声称操作系统剪贴板或 IME 已验。
- 早期折叠检查点已按用户最终决定撤销，最终交付不存在折叠组件、范围存储、额外快捷键或替代编辑模式；保留基线原生粘贴/输入/附件/焦点处理。
- 语言覆盖见能力页的精确残余，不是整个 GUI 已全部翻译；运行中服务错误/模型原文也不应自动翻译。
- 搜索不建立全库正文索引，不无限读取首问；记录不完整明确提示。永久删除测试仅一次性记录，未删除用户内容。
- 初始 Rust RED 曾被本机缺失依赖缓存阻断，不把该失败当作行为回归证明；之后离线锁定依赖来源完成测试。本轮未声称已有用户问题在所有平台重现。CLI 种子准备曾偶发将紧邻输入的 Enter 留在编辑器，尚未进入 GUI；隔离 PTY helper 增加仅测试可选的输入稳定间隔（默认不变，本用例 1.2 秒），最后完整两组 Electron 检查均通过，不把夹具失败当产品修复证据。

## 当前会话归档离场回归（2026-12-03）

基线 `f09a2c2`。在隔离 macOS `npm run dev`、真实 Electron/preload/Rust 和本机回环模型上复现：归档已成功、侧栏已移除，但主栏仍保留归档会话及禁用输入框。原因是 renderer 的 `archiveAction` 只刷新归档状态，没有退出当前选择；并非归档落盘失败。修复只调整成功后的导航，不改 Rust、CLI/TUI 或工作过程展示。

- [原生回归脚本](../../../desktop/test/e2e/archive-current-dev.mjs)：修复前 `--expect-bug` 确认上述症状；修复后同入口确认返回同项目既有新对话草稿、输入框可编辑且获得焦点。重新打开归档仍保留原草稿与回复，恢复仍为同一 Thread ID；直接读取隔离 JSONL，归档/恢复前后字节一致，未触发额外发送。只拦截测试目录选择，未替代归档/恢复 IPC 或 Rust owner。
- [renderer 目录回归](../../../desktop/src/renderer/thread-catalog-check.mjs)：13 组检查通过。其中定时桥接替身控制归档响应，分别验证非当前会话、等待时换会话/项目、打开设置（含键盘焦点）或审阅均不抢导航；真实写者拒绝不跳转、不丢草稿；运行中归档仍先确认再释放。延迟时序属于受控 renderer 证据，不冒称原生并发时序全部已验。
- `npm run typecheck`、`npm run build`、`npm run test:shell`（34 项）通过；改动文件格式与 `git diff --check` 通过。

从 `CodebaseAgent/desktop` 复跑原生测试：设置 `CBA_QA_DEV_ROOT` 为当前 `CodebaseAgent` 绝对路径、`CBA_QA_TMPDIR` 为一次性测试根、`CBA_QA_NPM` 为 npm 绝对路径，然后执行 `node test/e2e/archive-current-dev.mjs <截图与结果目录> <隔离 CARGO_HOME> <Rust toolchain/bin>`。脚本实际调用 `npm run dev`，需隔离 Cargo 缓存具有 lockfile 对应依赖；无网络或真实模型账户需求。当前证据未覆盖原生 Windows，也未改动或重启用户验收工作区。
