# 正式 TUI 字符缓冲样例

本目录保存本轮生产 `draw_with_permissions` 经 Ratatui `TestBackend` 导出的真实字符格样例，使用公开合成输入。SVG 按 10×20 像素字符格、16 像素等宽字体无头栅格化为 PNG，保留生产颜色、布局、裁剪和宽字符位置；字体表现取决于宿主环境。

- [100列列表](list-zh-Hans-100.png)
- [100列只读详情](detail-zh-Hans-100.png)
- [40列英文完整信息](information-en-40.png)
- [40列繁体读取错误](error-zh-Hant-40.png)

复现字符缓冲：`cargo test --locked --bin codebase-agent export_collaboration_buffers -- --ignored`。输出位于 `.scratch/collaboration-ui/`，涵盖三语、40/100列、列表/详情/信息/错误/空态共30份 SVG 和文本；PNG由生成的SVG栅格化。合成场景不调用模型或读写真实对话。

设计依据为[已通过H5](../index.html)，本轮测试、复核和安装证据见[交付记录](../../../archive/2026-11-10-subagent-collaboration-ui-delivery.md)。用户已按本轮范围确认Deferred完成，见[验收收口](../../../archive/2026-11-10-subagent-collaboration-ui-delivery.md#用户验收与收口)；这些合成字符样例不构成全部平台与终端组合的验证。
