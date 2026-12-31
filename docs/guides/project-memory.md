# 项目工作记忆

Clew 会在需要时记住当前代码库的长期经验，例如「跑单测要加 `--test-threads=1`」。它不是会话摘要或新的授权规则，也不保证模型每次都主动记录。可直接要求“记住这点”。

记录位于本机 `~/.clew/memory/<project-key>/`，索引是 `MEMORY.md`，详细经验保存在按主题命名的 Markdown 文件。项目 key 来自规范化绑定工作区路径，换项目不共享。独立 worktree 也分别保存，这是按 Clew repository binding 隔离的选择，不照搬 Claude Code 的共享 worktree 目录。

## 查看和纠正

TUI 输入 `/memory`，浏览后 Enter 编辑；Ctrl-S 保存，Ctrl-D 删除文件。单条经验可直接编辑文字移除。`a` 关闭或开启自动记忆；关闭不删除文件，仍能人工管理。Desktop 在设置的工作区记忆入口执行相同操作，并能搜索主题全文。

手动编辑磁盘文件也支持。修改在下一任务轮载入；正在进行的轮次保持开始时的上下文。开关关闭后，Agent 的后续记忆工具调用立即返回关闭状态，不等待重启。

## 经验提升为规则

先选择已保存的记忆，打开提升预览。工具显示将写入的完整项目根 `AGENTS.md`，包括原有内容。确认才写入；取消不写，期间目标或经验变化则要求重新预览。该动作会改变代码库，仅用户管理界面开放，Agent 记忆工具没有此权限。大于项目规则加载预算的 AGENTS.md 仍遵循已有规则截断行为，宜只提升精简成熟经验。

## 预算与异常

- 默认投影索引最多 200 行 / 25 KiB，不把主题全文塞入每一轮。超出会提示整理，原文件和主题仍完整保存。不会后台删除或调用额外模型整理。
- 单文件读写上限 1 MiB，拒绝 NUL、非 UTF-8、符号链接及子目录/越界文件名。文件名可用中文，只需简单 `.md` 名称。索引上限与文件上限不同。
- 工具按 32 KiB 分页读取，全文搜索按 100 命中分页，单命中展示前 500 字符。可继续读取详细内容。没有向量服务、Embedding 费用或常驻索引进程。
- Desktop 的记忆请求单独允许 6 MiB + 64 KiB JSON 信封，覆盖 1 MiB 文件的最坏转义；响应 8 MiB。其他 desktop-data 请求保留既有 64 KiB，不扩大其他接口。
- 单项目写操作用进程间文件锁和版本冲突保护。外部编辑不会被旧版本覆盖；锁忙可重试，不强停会话。
- 杂文件或损坏主题会跳过并在管理页提示。索引不可读只产生记忆不可用提示，正常会话继续。请不要存 API keys、tokens 或其他凭据；不声称通用文本能自动识别所有秘密。
- 文本记忆可能过时，使用前按需复核。删除持久记忆不从此前真实对话/工具回执中抹除已出现的文字。

## 验证入口

- `cargo test --locked -p clew --lib project_memory`
- `cargo test --locked -p clew --lib memory_is_unprivileged`
- `cargo test --locked -p clew --bin clew memory_panel`
- `cargo test --locked -p clew --test desktop_data project_memory`
- `cargo test --locked -p clew --test project_instructions project_memory`
- `desktop/`: `npm run typecheck`, `npm run check:ui-boundaries`, `node test/e2e/project-memory-check.mjs`（隔离合成宿主，默认使用本机 Chrome，可设 `CLEW_QA_BROWSER_EXECUTABLE`）。

成熟方案参考：[Claude Code Auto memory](https://code.claude.com/docs/en/memory)。采用 Markdown 索引/按需主题/人工管理，而非外部向量库；本项目的权限与 Repository Binding 仍以自身[共享契约](../contracts/BEHAVIOR_CONTRACT.md)为准。

手工粘贴导致索引超过单文件编辑上限时，会话仍只读取有用的索引前缀，不因总大小丢掉全部记忆；管理页提示精简，可用本地编辑器整理该超大文件。工具写入上限不静默提高，主题文件保持不变。

主题文件与总索引是分别原子保存的普通文件，不承诺跨文件事务。若主题已成功写入/删除但索引损坏或索引更新失败，回执仍明确报告已完成的主题动作并带 `indexWarning`，管理页提示异常，不把已落盘动作伪装成失败让 Agent 盲目重试。

读回缺失文件与已存在空文件是不同版本状态；如果另一窗口在编辑期间删除了文件，旧版本保存会明确冲突，不会复活已删除主题。未提交版本的写入只可新建确实不存在的文件。管理界面明确区分“主题已保存/删除，但索引未更新”的部分成功回执，提示整理 MEMORY.md。
