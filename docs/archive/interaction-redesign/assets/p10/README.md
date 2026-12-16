# P10 UI 展示证据

以下图片由真实 Ratatui `draw` 的 TestBackend 字符、颜色与背景缓冲导出，再由已有 Pillow 脚本映射。字体为 Consolas/微软雅黑；图片不模拟加粗、下划线、光标或鼠标，并非用户终端验收记录。样例只位于测试导出入口，未调用真实 Provider 或读取真实会话。

| 场景 | 证据 |
| --- | --- |
| 宽屏代码：Rust/Python 高亮、空行、中文与未知语言降级 | [syntax-wide](p10-syntax-wide.png) |
| 窄屏代码：高亮后仍保留代码背景和字符列宽 | [syntax-narrow](p10-syntax-narrow.png) |
| 宽屏时间线：动作/结果、工具名、历史/恢复来源及最新按钮 | [timeline-wide](p10-timeline-wide.png) |
| 窄屏时间线：Unicode省略，优先保留来源和失败/未知结果 | [timeline-narrow](p10-timeline-narrow.png) |
| 展开工具详情：输出错误与滚动到底的摘要、完整记录 | [timeline-detail](p10-timeline-detail.png) |
| 宽屏命令：主要命令及中文用途 | [commands-wide](p10-commands-wide.png) |
| 窄屏命令：名称与用途分两行 | [commands-narrow](p10-commands-narrow.png) |
| 短窗命令：浮层仍位于输入框上方 | [commands-short](p10-commands-short.png) |

在 CodebaseAgent 目录复现：

```powershell
cargo test --locked --bin codebase-agent export_reference_renderings -- --ignored
python docs/archive/interaction-redesign/assets/p6/render_cells.py p10-syntax-wide p10-syntax-narrow p10-timeline-wide p10-timeline-narrow p10-timeline-detail p10-commands-wide p10-commands-narrow p10-commands-short --output-dir docs/archive/interaction-redesign/assets/p10
```

原始缓冲在被忽略的 `tmp/interaction-reference/p4a/p10-*.json`。完整事件诊断仍保留在选中记录详情；摘要不改变核心 Trace、执行事实或历史。未知/无语言的代码块使用原配色，语法高亮不应用到用户输入、状态或工具正文。
