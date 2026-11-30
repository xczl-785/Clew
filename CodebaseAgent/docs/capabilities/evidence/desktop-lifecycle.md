# CBA Desktop：会话归档、项目列表与 TUI 续接

本页保存无接手按钮 v2 交付时的证据。随后[侧栏简化与自动发现](desktop-catalog-auto.md)移除了项目常驻工具行和桌面专用隐藏，已归档改从项目菜单进入；项目和会话无需手动刷新。

共享生命周期先独立验收并快进合入 `master`（`bd9a178`）；桌面只接这份受管目录事实及既有历史，不再造第二份归档数据。共享 CLI/TUI/stdio 的边界和验证见[共享阶段验收](../../practice/session-lifecycle-plan.md#共享阶段验收记录)。

| 操作 | 实际变化 | 不发生的事 |
| --- | --- | --- |
| 会话菜单「归档」与项目下「已归档」 | 归档切出活动列表；可阅读，显式恢复后用原 ID 继续。同一共享数据根的更新版 CLI 也遵循归档。 | 不更改日志、原始权限或工作区；不终止活跃客户端。旧版「从桌面侧栏隐藏」仍是独立的本桌面偏好。 |
| 项目菜单「从桌面移除」 | 只在本桌面移出登记，即使重启或自动再发现也不回填；显式打开原目录可以恢复。 | 不删除目录、Git、共享历史、收藏或草稿。此桌面仍打开或正在连接该项目时会拒绝，而不是静默中断。 |
| 热刷新 | 选中项目可显式刷新；窗口重聚焦触发受节流的列表及新项目发现；手动刷新总是可用。 | 不清当前会话、已加载历史或草稿，不自动取得写权，不让迟到响应复活已移除项目。 |
| 打开普通旧会话（和热刷新不同） | 普通历史不再显示带锁的「只读浏览 · 草稿仅保存在桌面端」横条。可以阅读和编辑草稿，不出现额外的接手按钮。点发送时按既有独占语义接续原 ID，只在当前请求成功后清草稿。 | 不按 TUI/GUI 创建端或残留锁文件推定占用。真实写权冲突才呈现当次失败，重新选择、刷新或重试清掉历史冲突提示；阻断时保留草稿、不静默重试或另开会话。归档失败反馈不拦输入动作。 |

新列表读取使用原项目身份验证和有界分页。窗口重新聚焦时仅查已选历史的受管头与归档标记，不下载、重放全部聊天。实际执行仍由 Rust 同一排他锁保证。Windows、正式账户或外部模型不在本轮验证；独立视觉审核是另一个工作，功能项通过不代表美学验收。

## Mac 原生验收

冻结产品提交 `7fcf9d0`；Mac arm64 目录包 `app.asar` SHA-256 `c677701fe364898fd431eb18d93cc509450653258bd77844aeee68fd8e5a585b`，深度 ad-hoc 签名核验通过。内置 Rust 与隔离安装 CLI 的 Mach-O UUID 一致；应用内重新签名后，两者的整文件哈希不同。所有原生场景都使用真实 Electron、真实 Rust、测试 Git 仓库和本机合成模型，不使用真实个人历史。

**独立生命周期 11/11；原桌面端到端 11/11；查找、用量与审批 5/5。** 冷启和手动热刷新能发现 TUI 历史及新项目。普通历史无接手按钮，直接发送到原 ID；实际持锁时模型收到零次请求、原草稿保留。TUI 退出后不重新改字，原草稿实际点击发送恰一次且未建新会话。GUI 来源已释放时同样显示；先前归档失败反馈挡住输入区的问题也以原复现顺序通过。归档跨重启仍只读、CLI 与 GUI 共用，恢复前后历史及权限不变。项目移除被本桌面运行者阻断，释放后冷启不复活，显式打开原目录恢复 Git、历史与草稿。当前远程图形会话未观察到可信的 OS 重聚焦事件：手动热刷新真机通过，自动重聚焦仅有合成事件覆盖。

宿主 15 项、目录 Rust 子进程 10 项、三种语言及有/无模型共 6 项实进程锁诊断、34 组合成界面检查通过；格式、TypeScript 和生产打包通过。全 Rust workspace 在本 Mac 两次为 **1723 通过、1 失败、21 ignored**：未修改的 Seatbelt 进程组回收用例在全量运行中报 `PermissionDenied`，单跑其所在组 8/8。共享主线独立为 1711/0/21，不混计。

| 真实包合成状态 | 实拍 |
| --- | --- |
| TUI 已退出，普通历史可直接发送 | [无占用提示、无中间按钮](desktop-lifecycle-images/05-closed-cli-history-neutral-preview.png) |
| 另一端确实持写权，发送没发生 | [当次失败与原草稿](desktop-lifecycle-images/06-actual-active-cli-conflict.png) |
| 归档后可看、不可发 | [已归档只读](desktop-lifecycle-images/02-shared-archive-open-readonly.png) |
| 移除项目后正常重启 | [项目未被自动放回](desktop-lifecycle-images/03-desktop-root-remains-removed-after-restart.png) |

### 复跑

依赖、CBA 独立 CLI 和本机 Mac 图形会话准备沿用[已有桌面验收](desktop-polish.md#可复跑入口)。用一个专用的空目录作 `QA`，指定对应 v2 Mac 包或从冻结提交构建，不导入用户历史。

~~~sh
: "${QA:?先设置绝对、专用的 QA 目录}"
cd CodebaseAgent/desktop
CBA_QA_TMPDIR="$QA" node test/e2e/desktop-lifecycle-check.mjs \
  --packaged "$PWD/release/lifecycle-v2/mac-arm64/CBA Desktop.app/Contents/MacOS/CBA Desktop" \
  --cli "$QA/standalone-cli/bin/codebase-agent" --artifacts "$QA/lifecycle"
~~~
