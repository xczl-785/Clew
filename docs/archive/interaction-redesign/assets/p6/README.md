# P6 恢复展示渲染证据

这些图来自真实Ratatui `draw` 的TestBackend字符缓冲，经Pillow映射为PNG；不是H5原型或用户终端实测。字体映射为Consolas/微软雅黑，未模拟真实终端加粗、光标、鼠标或字体差异。

- [主对话](recovery-conversation.png)：正常工具摘要不占据主对话，保留checkpoint及异常标记；默认阅读定位末尾。
- [宽屏历史工具详情](recovery-wide.png)：历史事实、Session/checkpoint边界与本次恢复动作分别标识，旧工具参数和Output按需展开。
- [窄屏未知结果](recovery-narrow.png)：观察区替换正文，保留底部输入；结果未知独立标识，详情超过视口时可滚动。

复现方式，在CodebaseAgent目录执行：

```powershell
cargo test --offline --locked --bin codebase-agent export_reference_renderings -- --ignored
python docs/archive/interaction-redesign/assets/p6/render_cells.py
```

第一条生成 `tmp/interaction-reference/p4a/recovery-*.json`，第二条需要Pillow和Windows字体。测试fixture不进入产品入口、不调用真实Provider。逻辑证据及用户验收状态见[任务状态](../../STATUS.md)。
