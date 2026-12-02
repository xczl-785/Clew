# 桌面会话、编辑与语言接入证据

## 范围与来源

以 `c87fa39` 为实现基线，按 2026-12-02 Desktop/TUI 对照清单中的会话与编辑组推进。永久删除复用 `ConversationCatalog` 持久化 owner/单写者锁，新增 archive-only 入口，不改变 TUI 原有删除模式。语言复用 `application_settings` owner、版本比较及系统探测。测试只在一次性 HOME/data/repo/linked-worktree 中运行，未读取用户会话或调用厂商模型。

## 已执行

- `cargo test --test conversation_catalog`：26 项通过。新增真实临时记录的归档删除、活写者、恢复后再确认、损坏标记保护；全标题（含展示截断之后）与首个提问检索；不匹配后续正文和其它项目；精确 1 MiB 边界及坏首提问标明覆盖不完整，空查询不读取原提问。
- `desktop/npm run typecheck`、`npm run build`、`npm run test:shell`（25 项）、`node --test test/composer-paste.test.mjs`（1 项）通过。粘贴标准测试 150/151 Unicode 标量与 CRLF/CR 三行。
- `desktop/test/e2e/desktop-sessions-parity-check.mjs --cli <本轮生产Rust程序>`：真实 macOS Electron、正常 preload/IPC、同版 Rust desktop-data/app-server、回环模型。真实 CLI 先创建两项目的隔离会话，再从桌面操作：
  - 改名后仍能从最初提问找到同一项目/ID；搜索不把另一项目混入；归档取消不删除、恢复仍保留原 ID、只有归档页有删除入口，明确确认才删除。
  - 英文二次确认有英文正文、Cancel/Delete permanently；项目名/ID保持原值，默认焦点为取消。
  - 三种语言立即切换，退出整个 Electron 后再次启动读取同一偏好。直接 Rust 查询验证环境启动覆盖、显式当前选择、CAS、损坏/未来偏好文件保持逐字不变；设置冲突从可见“重新读取”路径恢复。
  - 粘贴到空输入折叠，展开保留原生撤销；已有前后文本的混合粘贴保持可编辑与精确内容；折叠输入按 Enter，回环收到完整 Unicode 正文一次，无占位符。
  - 680px 通用设置不产生文档横向溢出；宽窗三语/窄窗与折叠输入截图随本次交付保留。

运行时显式设置 `CBA_QA_TMPDIR` 为本任务临时根；程序 staging 使用当前 `dist`/assets 和明确 `--cli`，不安装、不改日常服务。fixture 只为旧中文选择器在独立 HOME 写 `settings.json`；产品启动回退没有因此改变。

## 边界与未验证

- 真实 macOS Electron 不等于 Windows 原生已验。Windows 系统按钮/语言环境/输入法等待对应平台验收。
- 粘贴测试使用浏览器 ClipboardEvent 和原生编辑插入/撤销路径，不读写用户系统剪贴板；没有声称操作系统剪贴板或 IME 已验。
- 桌面折叠是安全适配：仅全选/空白独立块折叠，混合草稿不做 TUI 式块占位；不会为了折叠引入第二套文本存储或破坏原生撤销。
- 语言覆盖见能力页的精确残余，不是整个 GUI 已全部翻译；运行中服务错误/模型原文也不应自动翻译。
- 搜索不建立全库正文索引，不无限读取首问；记录不完整明确提示。永久删除测试仅一次性记录，未删除用户内容。
- 初始 Rust RED 曾被本机缺失依赖缓存阻断，不把该失败当作行为回归证明；之后离线锁定依赖来源完成测试。本轮未声称已有用户问题在所有平台重现。
