# P7 Markdown渲染证据

PNG来自真实Ratatui `draw` 的TestBackend字符与样式缓冲，使用Pillow映射；不是H5或用户终端实测。字体为Consolas/微软雅黑；图片未模拟加粗、斜体、删除线、下划线、光标和鼠标效果，这些样式另由Span属性测试验证。

- [宽屏](markdown-wide.png)：标题、强调、引用、嵌套列表、带语言标签的代码块及链接。
- [窄屏](markdown-narrow.png)：正文占满可用宽度，底部输入保持固定。
- [原文降级](markdown-fallback.png)：表格、HTML、脚注保留可读文本；图片只显示说明与地址。
- [合成预览](markdown-preview.png)：未闭合代码块可读，活动回答标为生成中/未交付。此图是离线显示验证，不是已接入真实流式Provider的证明。

在CodebaseAgent目录复现，无需Provider：

```powershell
cargo test --offline --locked --bin codebase-agent export_reference_renderings -- --ignored
python docs/archive/interaction-redesign/assets/p6/render_cells.py markdown-wide markdown-narrow markdown-fallback markdown-preview --output-dir docs/archive/interaction-redesign/assets/p7
```

原始数据在被忽略的 `tmp/interaction-reference/p4a/markdown-*.json`，Python需要Pillow与Windows字体。沿用P6的映射脚本并增加可选输出参数，默认P6复现方式保持可用。交付与用户终端验收见[STATUS](../../STATUS.md)。
