# 早期模型菜单渲染快照

来自真实Ratatui TestBackend字符/样式缓冲，使用既有Pillow导出脚本；不模拟光标、鼠标、加粗/下划线，也不代表用户终端手动验收。数据只在测试导出入口。

这些图保存选择/配置分离前的菜单，是traceback-only，不是当前`/models`界面或模型接入规格。当前布局查[界面契约](../../contracts/INTERFACE_CONTRACT.md)，操作查[人工流程](../../guides/model-service-testing.md)，阶段来源查[归档](../../archive/2026-10-10-model-access-closure.md)。

| 场景 | 图 |
| --- | --- |
| 宽屏模型菜单：当前项、不可用选项、模型与协议详情 | [wide](models-wide.png) |
| 窄屏：详情换行 | [narrow](models-narrow.png) |
| 短窗：PgUp/PgDn滚动读取详情 | [short](models-short.png) |

当时的导出方式（仅供追溯，不作为新界面验收入口）：

```powershell
cargo test --locked --bin codebase-agent export_reference_renderings -- --ignored
python interaction-redesign/assets/p6/render_cells.py models-wide models-narrow models-short --output-dir docs/assets/model-service
```
