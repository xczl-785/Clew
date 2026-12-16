# P8 背景、边距与底部层级证据

[用户基准图](user-baseline.png)是用户提供的 Windows Terminal 截图原件。宿主外围留白为 RGB(12,12,12)，旧程序正文底色为 RGB(16,20,25)。外围留白在字符网格之外；本次匹配所观察到的深色宿主背景，不修改终端配置，也不声称删除原生 padding。

以下 PNG 来自真实 Ratatui `draw` 的 TestBackend 字符和样式缓冲，经现有 Pillow 脚本映射。使用合成消息，无真实 Provider、密钥或会话历史；不是终端截图。字体为 Consolas/微软雅黑，不模拟光标、加粗、斜体或下划线。

| 场景 | 图像 | 字符网格 |
| --- | --- | --- |
| 宽屏及观察栏 | [shell-wide](shell-wide.png) | 150×40 |
| 窄屏 | [shell-narrow](shell-narrow.png) | 60×28 |
| 短窗口 | [shell-short](shell-short.png) | 40×12 |
| 运行中 | [shell-running](shell-running.png) | 100×32 |
| 空白会话 | [shell-empty](shell-empty.png) | 100×26 |
| 多行输入 | [shell-multiline](shell-multiline.png) | 100×30 |
| 失败状态 | [shell-failure](shell-failure.png) | 40×28 |

在 CodebaseAgent 目录复现：

```powershell
cargo test --offline --locked --bin codebase-agent export_reference_renderings -- --ignored
python docs/archive/interaction-redesign/assets/p6/render_cells.py shell-wide shell-narrow shell-short shell-running shell-empty shell-multiline shell-failure --output-dir docs/archive/interaction-redesign/assets/p8
```

原始数据为被忽略的 `tmp/interaction-reference/p4a/shell-*.json`。状态及用户终端验收见 [STATUS](../../STATUS.md)。
