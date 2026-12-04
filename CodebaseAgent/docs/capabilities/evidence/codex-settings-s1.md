# 桌面日常设置 S1：工作区、快捷键、已归档会话

归档条目记录的是 S1 当时行为；当前默认列表、跨页搜索与筛选见[归档能力与复验](desktop-settings-archives.md#默认可见项目筛选和有界翻页)。

在已认可的[设置版式](codex-settings-visual.md)内补充三处日常能力，实施边界见[设置计划](../../practice/cba-desktop-codex-settings-plan.md)。没有新增或修改主进程/IPC/Rust 写接口，没有调整权限、模型接入、外观或输入逻辑。

| 路径 | 当前表现 | 真源与边界 |
| --- | --- | --- |
| 设置 → 工作区与目录 | 列出登记的本机文件夹，区分当前，按需复制原路径；现有目录选择器取消停留，成功回工作台；本机改显示名称。下方按组显示共享运行配置、桌面本机偏好和宿主平台。 | 项目走现有登记，路径走运行该实例的宿主。在设置不读配置、凭据、不检测 Git 类型，也不推断外部 CLI 用了哪个配置；只告诉人确证位置与哪里能检查 Git。 |
| 设置 → 快捷键 | 输入/粘贴动作名、键序或常用表示别名；结果随本机平台和发送偏好显示。无结果可清除，Esc 有筛选时先清除，退出设置后原快捷键照常。 | 无全局键盘捕获、无改绑，无不存在的 Codex 命令；只是查当前 CBA 有的操作。 |
| 设置 → 已归档会话 | 对显式选定项目已加载标题进行筛选，不匹配仍能主动加载下一页。切项目清筛选；成功恢复的是原 Rust ID，保留筛选词，使用刷新后的游标重取不超过已加载页数；恢复或列表刷新失败分别提示。 | 现有共享归档/恢复。只读打开、不删除、不扫描全盘或跨项目；筛选本身没有发 Rust 查询。 |

## Mac 开发入口验收

- 在独立 AgentLab-gui-dev 使用真实 `npm run dev`、Electron 45.5、Rust sidecar、本地模拟端点和隔离 HOME/应用数据。用两个真实 Git 工作区（普通 repo 与已有 linked worktree）验证原路径与当前项目、打开/取消、改显示名。截图中路径全为合成项目；4 次点击复制的字符串检查在测试实例替换目标，不写日常系统剪贴板。共享 Rust config 与测试前内容完全相同。
- 真窗验证动作名、Cmd/⌘ 键序、无结果、清除、Esc 和原 Meta+K 返回可用；Node 单测覆盖非 Mac 的 Ctrl 表示和三种发送选择，**不是 Windows 实机**。
- 同一 Rust 布局下测试 A 项目 48 条、B 项目 2 条归档；首批 45 条无后页标题，主动加载下一页才命中；在筛选中恢复原 ID，A 的后两页剩 47 条仍可筛；切 B 不混入 A。验收核对 Rust 原始持久记录，不模拟归档 IPC。
- 窄暗验证设置内容没有横向整页溢出，现有 Ariadne 模型/服务入口和外观双列样例正常。未使用真账户、真 API Key、费用模型或 Windows；不以本批验证代替保护输入与真实默认钥匙串测试。
- 既有设置 Electron+Rust 回归 8 项：三档发送、Chromium 的真实合成中文组合事件（不等于系统 IME 候选窗）、实际插话和下一轮、权限事实无写、偏好重启、原归档只读与恢复。搜索静测 3 项；TypeScript、Prettier 与 Git 差异检查通过。

| 实测画面 | 入口 |
| --- | --- |
| 工作区与配置来源 · 1200×800 浅色 | [真实合成双工作区](codex-settings-s1/01-workspaces-light.png) |
| 快捷键查询 · 1200×800 浅色 | [键序匹配](codex-settings-s1/02-shortcuts-light.png) |
| 归档筛选 · 1200×800 浅色 | [已选项目的新筛选位置](codex-settings-s1/03-archives-light.png) |
| 快捷键查询 · 680×700 深色 | [窄窗仍可操作](codex-settings-s1/04-shortcuts-dark-narrow.png) |

验收仍在用户 `AgentLab/CodebaseAgent/desktop` 执行 `npm run dev`（先自行正常退出旧 CBA，避免单实例重新聚焦旧窗）。开发区目标回归：`node --test test/settings-search.test.mjs`；同一 GUI 的回归套件 `CBA_QA_TMPDIR=/absolute/disposable/test-root node test/e2e/settings-preferences-dev.mjs --cli /absolute/final/codebase-agent`，数据路径是隔离夹具，不用本机日常资料。


本批真入口复跑：在独立开发副本的 `CodebaseAgent` 中，已安装依赖及 Rust 工具链，另给专用 QA 根和有缓存的 Cargo home（不要用用户的工作树、真实配置或真实剪贴板）：

```sh
CBA_QA_DEV_ROOT="$PWD" CBA_QA_TMPDIR="$QA/runs" CBA_QA_NPM="$(command -v npm)" \
  node desktop/test/e2e/settings-s1-dev.mjs "$QA/artifacts" "$QA/cargo-home" "$RUST_TOOLCHAIN_BIN"
```
