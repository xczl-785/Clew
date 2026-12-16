# P9 正文与信息展示证据

图片来自真实Ratatui `draw`的TestBackend字符/样式缓冲，经现有Pillow脚本映射；字体Consolas/微软雅黑，不模拟加粗、下划线、光标及鼠标。样例只在测试导出入口，未调用真实Provider、读取真实会话或改写Thread事实。图片不是用户终端验收。

| 场景 | 证据 |
| --- | --- |
| 150列正文：对齐表格、语言/连续代码背景/空行/结束标记 | [polish-wide](polish-wide.png) |
| 40列正文：单元格软换行 | [polish-narrow](polish-narrow.png) |
| 20列正文：按记录/字段竖排；正文超过视口，初始定位末尾 | [polish-stacked](polish-stacked.png) |
| 工具身份、参数与错误结果标题分层 | [polish-details](polish-details.png) |
| 长输入显示可见行范围，草稿保留 | [polish-input](polish-input.png) |
| 会话标题、操作、当前及不可恢复状态 | [polish-sessions](polish-sessions.png) |
| 会话空列表与返回提示 | [polish-sessions-empty](polish-sessions-empty.png) |

在CodebaseAgent目录复现：

```powershell
cargo test --offline --locked --bin codebase-agent export_reference_renderings -- --ignored
python docs/archive/interaction-redesign/assets/p6/render_cells.py polish-wide polish-narrow polish-stacked polish-details polish-input polish-sessions polish-sessions-empty --output-dir docs/archive/interaction-redesign/assets/p9
```

原始缓冲在被忽略的 `tmp/interaction-reference/p4a/polish-*.json`。表格来源位置按原始行保留，单元格内强调/代码标记转成文本，不保留每个内联片段的独立样式；极窄列用既有可见字符替代规则处理双宽字形。未引入语法高亮、复制/打开链接或新的会话操作。进度及最终人工验收见[STATUS](../../STATUS.md)。
