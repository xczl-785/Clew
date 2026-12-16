# P4a 渲染证据

这些图来自 `src/tui.rs` 测试入口 `export_reference_renderings` 调用真实 Ratatui `draw` 后的 TestBackend cell buffer，再用 Pillow 将字符与前景/背景色映射为 PNG。它们不是 H5 原型，也不是 Windows Terminal 截图；字体映射为 Consolas/微软雅黑，未模拟终端加粗、光标及鼠标效果。

原始 cells 可在 CodebaseAgent 目录复现，无需 Provider：

```powershell
cargo test --bin codebase-agent export_reference_renderings -- --ignored
```

输出至被忽略的 `tmp/interaction-reference/p4a/*.json`。fixture 仅位于 `cfg(test)`，不为生产引入样例数据开关。

| 区域 | 核对结果 | 证据 |
| --- | --- | --- |
| 全局、页头 | 深色底、青蓝强调、弱分隔；两行页头、仓库短名、观察模式入口 | [宽屏](wide.png) |
| 对话 | 角色标签、用户侧线、段落留白和异常配色；正文保持纯文本 | [普通宽度](ordinary.png)、[失败](failure.png) |
| 观察栏 | 40列侧栏、选择背景、详情分隔；完整路径/身份/容量移至可折叠元信息 | [宽屏](wide.png)、[元信息](metadata.png) |
| 窄屏 | 主动观察替换正文，底部输入保留 | [窄屏观察](narrow.png) |
| 底部 | 状态/容量、单行输入、帮助层级；无发送按钮 | [运行](running.png)、[空白](empty.png) |
| 容量异常 | 优先显示已有告警，窄屏逐级缩短数字 | [40列告警](narrow-warning.png) |

对照来源为用户修订要求、`prototype/style.css` 和宽窄预览。字符网格、字体及换行由终端约束，不能承诺网页像素一致。真实 Trace 和已有状态保留英文，丰富状态投影留 P4b；多行输入 P5、恢复展示 P6、Markdown 和高级节点样式 P7。

独立审查发现的窄屏告警截断和详情展开提示不符均已修复，一次收敛复查通过。剩余实际终端字体、鼠标手感及视觉接受度由用户验收。
