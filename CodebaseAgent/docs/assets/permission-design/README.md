# 权限界面设计预览

2026-11-06，用户先要求通过 H5 探索权限切换与审批界面，随后确认修订方向并授权分项实施。打开 [index.html](index.html) 可追溯原方向稿；[permission-preview.html](permission-preview.html) 是当时会话内展示的可编辑片段。[实际生产绘制](implemented/index.html) 已更新为真实用户反馈后的摘要/空行版本，当前交付状态看 [STATUS](../../STATUS.md)。原型不接生产权限、模型或命令执行，不代替实现测试；当前布局以生产绘制及契约为准。

首稿因脱离现有界面被用户否决，现已重做。主界面按用户新提供的空白页截图还原：正文留空、工程名与模型信息在输入区上方、底部输入和快捷提示。配色来自 `src/tui.rs::theme`，无边框深色弹层、标题/esc、青色 `›` 与纵向列表来自 `src/tui/modal.rs` 和 `src/tui/permission_approval.rs`。不增加顶部品牌栏、网页卡片或横向审批按钮。

沿用之前 [H5 原型](../../../interaction-redesign/prototype/README.md) 的终端表达约定：等宽字、统一字号和整行间距；演示场景控制位于产品画框之外。H5主界面为基于源码/截图的 HTML 重建，不是真实 Ratatui 缓冲导出或原生终端截图；`implemented` 才是实际生产draw的离线夹具。历史消息区展示方式见 [设计与真实 TUI 对照说明](../conversation-design/README.md)。旧独立原型没有修改。

包含空白/已有对话权限切换、Full 二次确认、人工危险命令/扩权申请、自动审查与政策拒绝。保留当前权限与待选项区分，完整参数及请求归属可展开；Session 相同动作授权不写成整个持久对话放行。审批默认拒绝，批准与执行结果分开。键盘操作在产品区域的控件取得焦点后生效；页面外场景控件不属于目标终端界面。

权限弹层从固定 15 行改为内容高度，人工审批从固定 28 行改为内容高度；保留上下键与Enter操作和人工审批的鼠标选用。选档只显示当前选项说明，完整审批参数和精确请求归属由d进入详情页，Enter返回；审批Esc始终停止所属轮次。Full二次确认保留完整边界。这些已进入第一项产品实现；H5鼠标选档只是模拟，生产权限选档仍沿原键盘入口。自动审查/策略拒绝的旧H5弹层场景不属于产品目标；后续已实现工具节点呈现，产品无对应弹层，见[分项交付](../../archive/2026-11-06-permission-ui-delivery.md)。H5保留方案讨论时的原样，不据此重开旧弹层。

来源字段和命令参数为合成样例；没有实现请求队列、多语言或生产状态同步。主界面输入区域仅可点击重新打开演示，不提交消息。

H5制作时做过片段结构与JavaScript语法检查；内置浏览器不可用，没有浏览器视觉验收。生产TestBackend验证三语、小窗口、详情返回/切请求及Full确认；本轮更新为10组缓冲，新增接近用户截图的长身份、长脚本、写入权限申请。普通写入摘要只显示真实范围与申请理由，危险样例仍显示命令与风险；两者均有分区空行。插图使用Pillow和Windows字体，Reset色在原JSON保留null；插图空白默认格采用面板底色，不是原生终端截图。

实际缓冲复现：

```text
cargo test --locked --bin codebase-agent export_permission_ui_buffers -- --ignored
python docs/assets/permission-design/render-buffers.py
```

普通写入申请摘要宽/窄为66×15、36×18；新增[宽屏样例](implemented/write-scope-wide.png)和[窄屏样例](implemented/write-scope-narrow.png)可核对实际文字。权限选择和Full确认维持原布局，完整尺寸及原字符/颜色见每份JSON；真实终端体验仍由用户核验。

更新片段后可生成独立页：

```text
python <visualize-skill>/scripts/render.py <this-directory>/permission-preview.html <this-directory>/index.html
```
