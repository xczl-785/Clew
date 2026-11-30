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

[可观察契约](../contracts/DESKTOP_CONTRACT.md) · [能力和验证](../capabilities/desktop-local.md) · [项目范围](../practice/cba-desktop-gui.md)
