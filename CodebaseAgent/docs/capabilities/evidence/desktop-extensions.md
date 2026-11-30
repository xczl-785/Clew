# Desktop：项目路径、Skills、子代理记录

状态说明：下表区分 GUI 的实际效果和底层能力。这里没有新增模型工具、技能安装器、子代理协调器或文件索引服务。适用 CBA 本地桌面，不代表远程会话。

| 能力 | 通过 GUI 可以做什么 | 边界及原因 |
|---|---|---|
| 引用文件（含第一条消息） | 输入工具栏选择项目内文件，在光标处插入可还原的仓库相对路径。空格路径带引号；不自动提交。 | 原生单文件对话框只返回用户所选路径的名称。检查逻辑路径和实际路径，不接受项目外、Git 管理区或危险控制字符。名称不是附件，具体读取仍需通过现有工具权限。 |
| 已连接会话中的 `@路径` | 输入非空 `@查询` 触发仓库相对路径模糊查找，支持文件/目录、上下键、Ctrl-P/N、Tab/Enter、Esc，以及 F9 包含忽略项。只替换光标处 token；选定后仍是可编辑普通文字。 | 使用同一 FileSearchSource、FileIndex 和从 TUI 抽出的共享 FileSearchUi，复用已绑定会话权限；空闲才能启新 I/O，执行中明确暂缓。未占用会话的历史/空白草稿保留手选，不为建议获取 writer。没有正文注入、外部路径或常驻索引。 |
| Skills 目录 | 输入工具栏「＋ → 查看技能」读取该项目的真实目录。展示名称、摘要、来源、可用/禁用及仅显式/允许自动使用，支持过滤、刷新和不完整提示。 | 使用配置存储、discover_roots、SkillCatalog；不将正文、访问口令或身份路径传给渲染进程，不创建 watcher。目录只读；对明确可判定的名称可插入普通 `$name` 草稿，不会发送或提前运行。当前桌面 Start/Steer 走纯文本，不将名称冒充 core 的强类型 SkillSelection。见[作用域和回归](desktop-session-extensions.md)。安装和管理由原有渠道负责。 |
| 子代理记录 | 已保存的当前父会话顶栏按已确认的实际子记录显示「子代理」，列出保存的直接子记录、模型和持久生命周期；选择后可分页读取记录。失败可重试，不把未知当无子。入口范围和回归见[会话扩展](desktop-session-extensions.md)。 | 复用 SubagentCatalog 的父/子/仓库校验及 JsonlThreadStore 的校验快照。Legacy/可恢复/已关闭都不是实时调度状态。不会因查看接管、恢复、发指令或改写活跃子任务。跨进程 live 协调句柄不属于只读目录；不将持久状态冒充运算状态。 |

## 依据

- Codex 公开源码快照 `89461ea`：`codex-rs/app-server/src/fuzzy_file_search.rs`、`codex-rs/tui/src/bottom_pane/skill_popup.rs`、`codex-rs/tui/src/multi_agents.rs`。观察：文件候选、明确选择的技能、多代理具有独立用户入口。桌面上的侧栏位置和面板文案是 CBA 的呈现选择，不主张闭源客户端交互逐项相同。
- CBA 的权威语义：[文件路径引用](../../contracts/FILE_REFERENCES_CONTRACT.md)、[技能](../skills-local-packages.md)、[子代理](../subagents.md)。工作区授予不等于每个文件都可读。历史清单不等于实时运行队列。
- 接线：`desktop-data skills/childAgents/childHistory`、`app-server --stdio file_candidates`（无 socket），`desktop/src/renderer/Extensions.tsx`。空查询关闭，Start 取消并等待本查找工作者真正退出，active 转发不调用目录扫描。打开技能或历史不创建模型回合。

## 可重复核验

| 命令 | 证明什么 |
|---|---|
| `cargo test --offline --bin codebase-agent desktop_extensions` | 独立合成 HOME 的真实技能 metadata 与禁用状态；不返回正文或路径；子任务被 writer 占用仍可只读；其他父/项目、上跳路径被拒，文件字节不变。 |
| `cargo test --offline --test app_server_stdio` | 实际二进制和管道：普通/忽略/禁读路径的结果；正文不外泄、查找不创建会话、取消清空；搜索紧接 Start，活动轮查询明确暂缓并能继续接收/关停。其虚拟提供商只用本机 loopback。 |
| `cargo test --offline --bin codebase-agent file_completion_ui` | 共享控制器继承的四项回归：查询更新、模式与过期结果隔离、独占/活动轮暂缓、真实任务回收。 |
| `cd desktop && npm run typecheck`；安装态交互见[独立验收记录](desktop-acceptance.md) | 类型和 UI 真机点击分开记；只跑了源码测试不算安装验证。 |

测试没有读取用户真实 HOME、凭据或模型账户。渲染端不会自动执行技能描述、仓库内容或子代理历史中的任何指令。

### 本轮结果（macOS arm64）

- 以上三组 Rust 门禁分别 **2/2、4/4、4/4**，TypeScript 类型检查通过。
- 独立 QA 在真实 Electron + Rust 中点验：项目技能 `qa-workflow`、子代理空态、手动选择文件回填，以及 `@rev` → `review.txt` → Enter；Enter 没有触发模型请求。运行中暂缓由真实 stdio 测试验证，非空子记录校验和持有 writer 期间读取由 Rust fixture 验证，两者均不冒充 GUI 点击结果。
