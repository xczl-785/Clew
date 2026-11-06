# 权限界面实际绘制样例

[实际生产绘制](implemented/index.html)展示人工审批、详情、权限选择和Full确认的TestBackend字符缓冲；当前规则见[界面契约](../../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)，操作见[审批指南](../../guides/permission-approval.md)。本轮体验已通过，来源与覆盖边界见[收口记录](../../archive/closed/2026-11-06-permission-approval-ui.md)。

## 目录与证据边界

- `implemented/*.json`：生产draw的实际单元格文字、颜色、粗体、裁剪位置及终端尺寸，使用离线合成请求，不读取真实会话或调用模型。
- `implemented/*.png`和`implemented/index.html`：由上述缓冲生成的可浏览插图；浏览器/Pillow字体不等于原生终端截图，Reset色在JSON保留null，空白默认格的插图使用面板底色。
- `render-buffers.py`：文档渲染器，使用Pillow和Windows字体；不是产品依赖。

10组样例包含接近用户反馈的长身份/长脚本写入申请。普通写入摘要为66×15、36×18，分别见[宽屏](implemented/write-scope-wide.png)与[窄屏](implemented/write-scope-narrow.png)；默认显示宿主实际写入位置与申请理由。危险样例保留命令和独立宿主风险，详情保存原始参数与精确身份。原生终端体验结论按用户实际反馈记录，不从插图推导全部平台覆盖。

## 复现

在工程根目录执行（导出用例为显式忽略项）：

```text
cargo test --locked --bin codebase-agent export_permission_ui_buffers -- --ignored
python docs/assets/permission-design/render-buffers.py
```

重新导出会覆盖本目录保存样例；比较旧结果前先保留基线。本次文档整理未重新运行导出或Cargo。

## 历史方向稿

旧[H5页面](../../archive/permissions/ui-prototype/index.html)与[源片段](../../archive/permissions/ui-prototype/permission-preview.html)归档到[权限历史包](../../archive/permissions/README.md)，仅保留方案讨论过程。其中Auto/策略拒绝弹层和早期技术信息摘要已不属于产品目标；当前布局看本目录实际生产绘制，不从旧H5恢复已退役界面。
