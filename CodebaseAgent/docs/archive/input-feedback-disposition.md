# 输入反馈显示归属：外部探索

日期：2026-10-27。调查方向已获用户采纳，明确作为首个实施阶段；本记录不代表代码已修改。顺序见[渐进方案](observation-retirement.md)。

## 问题与边界

用户认为上一轮公共消息整理已移除输入反馈显示，本次要求查清残留原因，并参考Agent TUI再决定F3移除后的错误全文归宿。目标是减少重复展示与快捷键，不新增独立错误弹窗、Toast或第二套滚动。F2/F3退役、随后统一弹窗Esc是已确认顺序；其他快捷键及运行中命令重构不随本调查启动。

## 本地事实

[公共本地系统通知交付](2026-10-27-local-system-notifications.md)当时明确保留输入校验、提交拒绝、未知命令和弹窗局部错误的原路径；实现将Skills操作通知迁入共用消息区，但校验错误仍写input_feedback。[公共消息生命周期](../architecture/shared-message-lifecycle.md)随后扩展持续操作和状态，继续保留原输入校验所有者。

这能解释当前代码为何存在，不能据此认定用户一直希望保留独立输入反馈区。“由谁判断错误”与“在哪里显示错误”应分开决策。

当前ComposerFeedback包括Submission、UnknownCommand、ExitWhileRunning。composer_feedback_text优先读这些事件反馈，空闲时回退到submission_blocked持续条件。InputGeometry为反馈预留至多约四行；draw_input裁剪全文后提示F3查看。公共notify_local已有立即显示UrgentError能力，复用Conversation换行、滚动、复制，且不改草稿、不进入Agent History或Thread。

## 外部证据

### 本地Codex

只读核对D:/Program/codex，HEAD为21597adaedc92cd7191c5a6fff266a397fb84436；检查的chatwidget.rs和chat_composer.rs未有工作区修改。它是本地参考版本，不宣称与用户安装二进制一致。

- `codex-rs/tui/src/bottom_pane/chat_composer.rs:3044`：未知命令产生InsertHistoryCell/new_info_event，然后恢复原草稿、附件和pending paste并返回，不提交。
- 同文件`:3067`：输入过长产生new_error_event，恢复草稿。只有嵌入式composer可能遮住消息区时，才额外短暂显示footer提示；这不是所有错误常驻双份显示的依据。
- `codex-rs/tui/src/chatwidget/slash_dispatch.rs:176`：运行中被禁止的命令通过new_error_event进入显示历史。
- `codex-rs/tui/src/chatwidget.rs:1600`：add_error_message复用add_to_history，不要求独立输入错误面板。
- 输入禁用占位提示仍存在，因此不能扩大为“Codex没有任何输入附近的状态”。本次借鉴的是提交/命令失败的呈现方式，不复制其命令行为或持久化语义。

### Gemini CLI

2026-10-27读取官方仓库main公开源码（可变分支，未取得固定commit，不代表本机安装版）：[slashCommandProcessor.ts](https://github.com/google-gemini/gemini-cli/blob/main/packages/cli/src/ui/hooks/slashCommandProcessor.ts)。

命令返回message时经addItem生成ERROR/INFO显示条目；异常catch也经addItem生成ERROR。MCP发现期间未知命令的诊断同样进入消息列表。其他未知斜杠文本可能作为普通输入，因此不能声称其所有未知命令都拒绝，也不采用这种不同的命令语义。

### 检索限制

尝试检索OpenCode TUI实现，目标源码获取失败；得到的Web/App提交Toast实现不属于TUI，未将其冒充TUI证据。未安装或运行外部项目，未修改外部仓库。

## 本地建议

撤回“公共消息全文 + 输入区摘要”建议，删除F3依赖的独立输入反馈显示区：

1. 输入校验失败、提交拒绝、未知命令等实际操作结果，通过公共本地消息显示完整说明；失败草稿仍由输入所有者保留。
2. 错误在实际失败边界产生，不在draw或每次配置轮询时追加。运行中需要立即处理的拒绝使用立即交付语义，不能等当前Turn结束才告诉用户输入未接纳。
3. submission_blocked仍是当前准入条件；保留can_submit判断。用户尝试提交时显示原因，不把同一条件按帧或轮询反复转成消息。不因移除文字槽而移除准入保护。
4. ExitWhileRunning作为操作提示保留合适语气，不把它标成模型失败；不改变退出/取消行为。
5. 配置、会话、Skills管理、设置等弹窗内部的错误仍在相应页面显示；当前不批量迁入主对话，以免被弹窗遮住。
6. 长错误使用公共消息区既有换行/滚动/复制；移除输入区F3全文提示及专属几何，不新增入口。沿用阅读锚点和新内容提示，不以强制滚到底部破坏用户阅读。
7. 普通本地消息只在当前视图可回看，恢复会话后不重放；不为了显示错误改变持久Thread格式或模型输入。

数据流为“输入校验/准入拥有者 → 一次操作结果 → 公共显示消息 → Conversation渲染”；草稿与准入状态继续由原所有者维护。公共消息不反向决定是否提交，不形成第二套输入状态机。

## 最小验证

未知命令/长错误/Skills选择失败/准入拒绝均完整显示且草稿保留；运行中拒绝即时可见；配置反复轮询不刷屏；一次失败不被多个交接点重复发布；长文复制与窄屏重排正常；无“F3查看全文”或输入错误固定区域；错误不进入模型History/Thread；已有弹窗局部反馈不受影响。

当前证据足以支持此方向，无须继续扩大Agent产品调研。用户已采纳并要求先完成公共反馈收敛，再移除F2/F3，最后统一弹窗关闭语义。
