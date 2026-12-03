# 桌面：归档不留在项目的活动会话树

参照 [Codex 桌面设置](https://learn.chatgpt.com/docs/app/settings#archived-chats) 与[查找归档](https://learn.chatgpt.com/docs/reference/troubleshooting#find-archived-chats)：归档列表从设置打开，包含时间与项目上下文；恢复后回到原侧栏位置。CBA 沿用设置的项目选择、标题筛选和分页，不扫全盘、不改变 CLI/TUI 与共享归档存储。

- 基线 `9a1feb8`：隔离 Mac Electron 的项目菜单仍可切入「查看已归档会话」，查看过程中项目树用归档名单替换活动名单；旧代码在重开归档视图时也会选择这个名单。新版本删除这条投影，不隐藏仍活动的项。
- `App` 工作台只读活动分页；归档成功使对应旧分页请求失效，移出精确项目/会话，收藏不绕过过滤。`SettingsArchives` 保持所选项目独立请求和 epoch（请求版本）守卫。明确从设置或全局会话查找打开的归档仍是只读；其存在不是侧栏成员关系。已有恢复、永久删除和共享写锁边界保持不变。
- 复跑：在 `desktop` 目录先 `npm run build`，并准备匹配的隔离 Rust sidecar；令 `CBA_QA_TMPDIR` 指向一次性目录，再运行 `node test/e2e/desktop-archives-check.mjs`。隔离 Mac Electron 实跑通过：确认归档后收藏项立即从展开的项目中移除、重启仍不出现、设置筛选与只读打开、二次确认取消无写入、恢复原项目和 ID 并保留原草稿及收藏。同版右工作区的设置返回、窄窗与归档只读继续通过。测试仅使用一次性项目、空 HOME 和回环模型，未验证 Windows 原生或用户历史。

- 组合验证基线：`ffbd3a6` 加本修复。Mac 690px 归档设置点返回，保留同一草稿并把焦点还给输入框；桌面目录 Chromium 夹具扣住归档前的活动页、归档后再放回，不会重新显示归档会话。两个旧的泛设置 Chromium 脚本在未修改的 `ffbd3a6` 和本版都停在 Escape 关闭设置的同一断言；这不等同于通过所有设置回归。
