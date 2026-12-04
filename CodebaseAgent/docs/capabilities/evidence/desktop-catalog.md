# Desktop：共享历史发现、只读翻页和安全设置（D1 / D5）

**范围**：复用 CLI/TUI 已有的仓库绑定、会话记录、标题和配置文件；不新建后端产品能力。这里验证的是 **Rust 子进程契约**，不以此推断打包、UI 可访问性、Windows/Linux 安装或真实账户接入通过。

## 用户能做什么

| 用户动作 | 实际数据源 / 状态边界 |
| --- | --- |
| 发现已有项目，在项目内分页浏览会话 | 仅枚举用户已有 CBA 管理的仓库分区及合格根线程。项目不存在、文件被移动、归档副本、外部 JSONL、子代理记录不因此成为可继续的根线程。空目录只读，不创建文件。无历史的手动项目由 Desktop 的项目收藏记录，不是假造一个会话。 |
| 点开一个会话，查看早期历史 | 使用原生展示投影；先看最新一页，向前翻页，页内保持时间顺序。用户/助手/可见工具调用与状态分别标注。不会运行、抢占、续接、修复或写回记录，不把未确认结果展示为已完成。当另一端正在写入，读到的是完整记录的只读快照，不是拥有该端的执行权或实时消息；面向自己的运行中任务应使用 stdio 事件。 |
| 改会话名称；清空恢复显示首个问题 | 调用原生 `ConversationCatalog::rename`，共享标题侧文件、文件锁、原子替换及防止延迟自动标题覆盖的标记。CLI/TUI 也会看到名称。原 JSONL、活动时间不变。 |
| 设置默认 model profile / 新会话默认权限 | 仅列可见且服务可见的 profile。读取版本后经原 ConfigStore 校验、持锁比较再保存；其他终端先保存则报冲突，需要重新加载。显式传入的模型/权限选择或已运行的会话不被重配。权限默认值是既有 `ask/auto/full_access`，不是新的允许清单；本地试验只写合成配置。 |
| 查看配置中的推理策略；调有明确声明的自定义 profile 默认等级 | Custom Responses 使用该 profile 的 `responses_reasoning_levels`；Custom Chat 使用该 service 的 `reasoning.supported_levels`。命令先检查配置声明，再走完整 AppConfig/ConfigStore 校验。未声明的等级不显示、不接受。运行中的覆盖、账户/密钥相关的动态等级、已验证的服务能力和缓存状态仍由已有模型选择器负责；该入口不探测网络、不读取账户凭据、不声称修改当轮模型。 |
| 查看配置里服务类型和协议 | 仅投影 service 标识、类型、协议、模型及显示名。不是认证/连通性验证；不导出 URL、auth、环境变量、请求体、账户或密钥。Skills 及子代理是分开的、按项目/父会话授权的投影。 |

**不在此切片**：搜索全仓历史正文、根会话分叉、核心归档/置顶、删除真实会话、提供者账户管理/联网探测、运行中模型/权限接管。按名称过滤、置顶及“隐藏在此设备”等纯界面状态如有提供，仅限 Desktop，不得宣称影响 CLI。直接落盘的 profile 默认策略不是 TUI 的运行中选择或“上次使用”。

## 传输及来源

- 配套二进制 `codebase-agent desktop-data`：调用者发送一个 JSON 到 stdin 并关闭写端；stdout 一个 JSON。本地一问一答，无网络端口；失败非零退出并返回 `error.code`。不接受自由文件路径、配置路径、自由命令；`repo` 为已选择目录，壳层负责原生选取，Rust 再核管理分区、物理父路径、ID、记录头的仓库绑定。
- `projects` 返回 `projects[].repo`；`list(repo,offset?,limit?)` 返回 `threads[{id,title,updatedAt}],nextOffset`；`owns(repo,id)` 只核记录头，不读正文；`read(repo,id,before?,limit?)` 返回有稳定位置标识的 `entries[{id,kind,text}],before,sequence,partialTail`。Read 状态是观察者快照。若数据源被外部替换/截断、条目在翻页间移动，应刷新，而非把位置当作持久数据库主键。
- `rename(repo,id,title)`；`settings(repo)`；`setProfile(repo,profile,version)`；`setPermission(repo,mode,version)`；`setReasoning(repo,profile,effort,version)`。版本是不携带原配置的比较令牌，真正的写入仍走原生逐字节版本比较。
- Codex 研究依据：同项目评估的 Codex 源码快照 `89461ea`，`codex-rs/app-server/README.md` 的 `thread/list`、`thread/read`、`model/list` 与归档边界。此处借的是**列表、详情、执行和受限设置分开的交互语义**，不是声称拥有 Codex 所有协议能力。CBA 的权威仍是 [持久化契约](../../contracts/PERSISTENCE_CONTRACT.md)、[恢复](../durable-thread-recovery.md)和[模型服务](../model-services.md)。

## 模型不可用时的本地线索

- `settings` 顶层 `diagnostic`：`no_visible_profile` 表示当前配置没有候选模型（含全部隐藏）；`configured` 只表示有候选，**不表示能连接**。
- `credentialStatus`：`env_missing` 表示已配置引用的环境凭据不在 Desktop 子进程环境中，或是空白/不能被运行时使用；`unverified` 表示该进程继承了非空值，未验证能否认证；`not_required` 表示自定义服务在 CBA 配置中不要求凭据，不代表服务已连接；`unknown` 表示本地钥串、账户型服务或非自定义服务状态不作猜测。未返回变量名或值；不探网络、不触发钥串读取、账户刷新或付费调用。
- 操作线索：没有候选模型，先用已有 CBA CLI/TUI 配置可见 profile；变量缺失，在本机配置后，从能够提供该变量的同一环境启动 Desktop，不在 GUI 中填写/显示密钥。
- 隔离测试包含配置为空、环境变量缺失/空白/合成非空、显式无认证、本地钥串只显示未知。返回体不得包含假凭据、引用、变量名或就绪承诺；只读配置前后相同。

## 资源边界与测量

- 侧栏列举只看根线程头、文件时间；仅本页无标题的项需要在前 24 KiB 内寻找首个问题，不全库解析正文。每页最多 60 项。分区有很多线程时仍需枚举本分区的文件头，没有新数据库或长期缓存。
- 单线程详情保留原生完整校验；**响应分页，并非磁盘分页**，每次详情仍读取并投影当前选中的单个记录。当前上限 64 MiB；超出明确报错、可在 CLI/TUI 使用原记录，不联读其它线程。单条展示上限 32 KiB，截断有省略标记且不损坏 UTF‑8/原档；工具预览更小。不能把这个切片当成任意大归档或多年历史的搜索/索引器。
- 2026-11-30，macOS，Debug 本地 fixture：65 会话、两次进程启动、两页侧栏共 45 ms；选中记录 **3,223,920 B，96 轮**，取尾部三项 **38 ms，响应 33,051 B**。这是一次可复验样本，非跨设备 SLA。
- 复验：在 CodebaseAgent 下执行 `cargo test --offline --test desktop_data --test conversation_catalog -- --test-threads=1 --nocapture`。真实 Rust 二进制，在独立 HOME/USERPROFILE、清空环境变量的子进程中读写 fixture：6 项桌面测试 + 17 项原目录测试通过。覆盖不存在不落盘、UTF-8 截断、持锁时读取、跨项目/路径拒绝、native rename 与 reset、标题不改历史、坏正文隔离、半截尾不修复、权限/模型/推理版本冲突、隐藏 profile/无声明等级和敏感字段不出进程。没有使用真人数据、Keychain 或付费模型。

## 桌面自动标题

生产 Rust app-server 只在真实桌面手动首个普通成功回合之后调度标题。复用 TUI 的共享标题任务和存储仲裁：使用该轮模型、只取有界文字问题与最终回答、无工具/项目规则/附件、一次机会、30 秒限时；失败、取消、压缩、定时和打开旧历史不启动辅助采样。标题独立于正式消息和回合终态，手动改名/清空继续优先。GUI 以原项目和唯一会话 ID 从现有目录读回，侧栏和顶栏一致；已有视图的临时标题不压住新持久标题。关闭应用或释放会话不等待尚未提交的标题。

复验：准备匹配的隔离 Rust sidecar 并从 `desktop` 运行 `CBA_QA_TMPDIR=/absolute/disposable node test/e2e/desktop-auto-title-check.mjs`。真实 Mac Electron 与回环模型验证首轮错误后首次成功、两个会话并行、主轮不等待拟题、共享标题读回、迟到的标题不能挤掉手改、失败保持回退和冷重开。Windows 与真实外部模型仍待验。
