# 桌面路径和技能候选｜复验

用户提供的 Codex 参考把 `@`、`$` 两个面板放在输入框上方，结果超出时在面板内滚动。CBA 原来把候选加到编辑表单里；路径索引虽然有目录，却可能在前 8 项按模糊分截断时丢掉深层同名目录。旧版 Electron 可分别复现这两点。

- 真实 macOS Electron 与本次构建的 Rust sidecar：1320×840 亮色与 680×510 暗色；录入同样文字时，候选打开、关闭前后输入外框、textarea 和工具栏的坐标与大小一致。窄窗多行草稿及较多技能时，候选仍在输入上方、标题栏下方，可用方向键滚动。Esc 保留草稿，Tab/Enter 确认候选不发送。受控输入法 composition 期间不确认技能。
- 项目草稿和已连接会话都能返回真实目录：短文件逾 8 个仍看得到 `@SRC` 同名目录；大小写不同、显式尾随 `/` 的完整目录名也能选择。选中的真实相对路径由普通用户文本发送，隔离模型夹具用现有只读 `list_files` 找到了该目录中的合成文件。文件结果仍保留；忽略项只在 F9 显式开启后出现，关闭复位，符号链接仍排除。TUI 排序、工作区文件树、技能语义和访问权限未改。
- 复验：在 `CodebaseAgent/desktop` 构建 sidecar 和 renderer，以隔离绝对路径设置 `CBA_QA_TMPDIR`，执行 `node test/e2e/desktop-composer-pickers-check.mjs`。可用 `CBA_RENDERER_OUTPUT` 收实际窗口图。Rust 回归执行 `cargo test --lib file_search`（9 项通过），包括保留 TUI 既有排序、搜索边界和目录精确匹配；共享异步补全 worker 回归 4 项通过。没有使用个人配置、项目或外部模型。未验证原生 Windows 与系统输入法。
