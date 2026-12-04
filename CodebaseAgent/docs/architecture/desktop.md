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

外部文件预览把「一次性用户选择」与「Agent 展示」分离。Electron main 只接受系统选择器返回的文件路径，沿已有文件预览边界形成有界、验证过身份的内存快照。React 原有右侧工作区拥有来源会话及标签；匹配的 Rust 手动根任务只通过已有 `workspace_control` 路由获得状态并管理标签，正文不进入 sidecar、审批材料或历史。该快照不产生任何仓库读取或进程权限，现有 Broker 及 `open_in_cba` 的路径边界均不变。

[可观察契约](../contracts/DESKTOP_CONTRACT.md) · [能力和验证](../capabilities/desktop-local.md) · [项目范围](../practice/cba-desktop-gui.md)
