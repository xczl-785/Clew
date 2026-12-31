# 受管 Git Worktree

显式隔离写入，不改变普通子 Agent 默认共享工作区行为。入口对齐 [Codex worktrees](https://learn.chatgpt.com/docs/environments/git-worktrees)：受管目录、继承当前未提交文件、独立会话、差异预览与显式合入。实现使用 Git 自带 worktree、影子索引、commit-tree、merge-tree、apply，没有复制第三方源码或引入依赖。

## 使用

- 新主会话：`clew --repo <目录> --worktree`。
- 分叉已有主会话：`clew --resume <完整会话ID> --worktree`。复制已完成历史前缀，原会话不变；新会话使用新绑定。Desktop 会话菜单的「分叉到隔离工作区」可选择已完成回合。
- 子 Agent：`spawn_agent` 增加 `"isolation":"worktree"`。省略时仍共享父目录，不支付 worktree 创建或快照成本。
- 父工具：`manage_worktree` 的 `list` / `diff` / `merge` / `cleanup`；后三项用返回的受管 `id`。活动子 Agent 或后台命令未收束时不可合入/清理；空闲身份保持可续派，不为合入强制关闭子方。冲突时工作区保留，可向空闲子方续派处理或直接在保留目录中解决，再次合入。
- TUI `/worktrees`：上下选择，Enter/d 看差异，m 合入，c 安全清理，x 预览并确认包含忽略文件清理，y 确认，n/Esc 取消。顶栏显示隔离分支。
- Desktop 左侧「隔离工作区」提供新建、差异、合入与清理；当前隔离会话显示分支名。会话菜单支持隔离分叉。

## Dirty 默认路径与合入

受管文件位于应用数据目录旁的 `<应用目录名>-worktrees/`，默认 `~/.clew-worktrees/`（Windows 用户目录同名）。与配置和会话存储分开，避免把可写 checkout 塞进宿主只读状态目录。源仓库不新增管理文件。

创建使用临时 `GIT_INDEX_FILE` 读取当前实际工作树，包括已暂存、未暂存、未追踪但未忽略的文件。Git 原 HEAD、分支、真实 index 和 stash 不变；受管分支从该内容快照出发。源绑定为 monorepo 子目录时，checkout 仍由 Git 创建完整仓库，但子 Agent 的 RepositoryBinding、默认 cwd 和继承工作区写权限均保持对应子目录，不扩大到仓库顶层；跨原绑定的净改动不自动合入。

合入针对「隔离创建时基线、隔离当前内容、目标当前内容」做 Git 三方预合并。成功后仅把目标与合并结果间的净 patch 应用到目标工作树，不改变目标真实 index、HEAD 或 stash。目标有无关未提交改动不阻断。同一文件不重叠修改由 Git 合并；冲突返回具体路径，不写冲突标记、不覆盖任何一方。

`merged` 与 `cleaned` 分别报告。合入后清理失败不冒充未合入；副本保留并明确说明。当前活动回合持有受管共享文件锁；仍有后台命令时锁延续到真实资源收束，后续回合仍可取回后台结果。合入/清理不会与同一 checkout 的 Agent 执行并行；正常用户自行从外部程序编辑文件仍需遵守常规 Git 协作方式，不宣称文件系统全局事务。

## 收尾、恢复与边界

- 子轮结束无净修改自动回收 checkout 和临时分支；有净修改保留，终态通知给出 id、分支、路径、文件清单、diff stat。仍有后台命令/待审批时保留，不能把终态消息误当所有进程均退出。
- `target/` 与 `node_modules/` 中由受管 checkout 产生、且被 Git 忽略的内容视为常见构建缓存，可自动清理；未从原工作区复制这些忽略内容。其他忽略文件默认保留、预览列明，用户可显式确认「包含忽略文件清理」。先 `git clean -fdX` 清理获准忽略项，再使用**非 force** worktree remove 保留 Git 对真实修改的最后检查。已有 Git 净修改或未合入 commit 不能由清理入口强删。
- 所有清理按受管标记、路径、Git common dir 和分支复核；只删除这一 checkout 的注册与预期临时分支，不运行全库 prune，不触碰用户自建 worktree。
- 清理后少量标记与 `refs/clew/worktrees/<id>` 私有快照引用保留，防止 dirty 基线/合入成果被 Git GC 清除。只读历史仍可打开而不重建 checkout；用户续开或对子方续派才恢复同一路径。回收磁盘 checkout 不等于删除会话历史。
- Git 仓库需已有初始 commit；非 Git 目录明确拒绝 isolation，不深拷贝构建产物。Git 必须支持 `merge-tree --write-tree`；不支持时保留成果并返回 Git 错误，不降级为覆盖拷贝。
- 隔离是工作目录、绑定与默认资源范围隔离，**不等于恶意代码 OS 强隔离**。用户明确 Full Access 时仍按原 Full Access 选择执行，不偷偷改成受限档；默认受限档将父目录写权限平移到隔离目录，原父目录只读。已有额外显式授权和网络策略继续保持，不建立第二套沙箱。
- 不自动 push；不自动提交用户原分支。受管私有快照只用于生命周期、合并和恢复。

## 定向复验

`cargo test --lib worktrees::tests`、`cargo test --lib worktree_fork_rebinds`、`cargo test --bin clew worktree`、`cargo test --test worktree_stdio`；Desktop `npm run typecheck`、`npm run check:ui-boundaries`、`CHROME_BIN=<Chrome executable> node test/worktrees-check.mjs`。

Windows 原生子代理命令用例可先设置 `MXC_TEST_HELPER` 为已构建的 `mxc-helper.exe` 绝对路径；仅测试二进制读取此变量，正式程序仍使用打包同目录 helper，不改变权限。Git 参数与影子索引路径统一简化 Windows `\\?\` 前缀，受管标记、真实路径与来源绑定校验保持不变。

测试包括真实 Git dirty/index/HEAD/stash保全、双 checkout冲突、二进制/中文/移动删除、monorepo子目录、普通缓存与其他忽略文件、异常残留与运行锁、实际 ProductionModel 本地回环的 spawn/编辑/受限命令cwd/合入/只读收尾续派/非 Git拒绝、实际desktop-data进程wire，以及TUI确认和真实React浏览器交互。平台与实跑结果在本批交付证据中列明；模拟供应商、无界面组件运行不替代真实供应商、Windows原生Git或用户体验验收。
