# Desktop UI 地基迁移 · Wave 2

默认隔离预览可运行。消息、活动、查找、编辑、用量与子记录已迁移到标准件；连续推进剩余波次，不合 master、不替换日常应用。

## 清零与变化

删除 activity.css、rich.css、conversation-find.css、edit-sent-message.css、sent-browser-annotations.css、extensions.css、usage.css。旧 CSS **26→19**，护栏发生项 **258→243**，数据圆环精确例外仍1，无新增豁免。同步移除 style.css 与 workspace-polish.css 中已迁移的消息规则，保留后续波次规则。

消息/工具活动使用 Disclosure，查找自动展开仍不泄露工具原始参数/输出；编辑、批注、子记录、用量改用统一 Dialog/Popover/Button。保留行为选择器。Skills 目录共享布局直接迁入组件，避免取消旧CSS后设置内列表失去样式。

## 实跑与反例

Apple Silicon Mac，真实 Chrome DOM、合成项目/数据与隔离预览。无真实模型调用或日常资料访问。

- typecheck、preview:typecheck、build、preview:build、check:ui-boundaries 全过。
- shell 212/212，renderer 单元62/62，preview 11/11。
- 活动展开/手动折叠/终态、全文查找自动展开及敏感工具内容隔离通过。
- continuity、composer-search、command-activity 浏览器场景通过，包含冲突刷新再提交、重试草稿、队列先后与取消。
- 消息标准件独立无旧CSS夹具7/7：子记录双层Esc/回焦、用量及空态、批注悬停与键盘、编辑失败保留草稿、审批失败、390px深色无溢出、设置内Skills加载/空态/网格。
- 用量缓存边界测试通过；Windows chrome实际DOM布局、默认三栏/右栏拖动/390px抽屉与portal焦点复验通过。
- 当前源码离线编译Rust CLI成功；实际两路STDIO sidecar的resume与notify两种完成路径，命令活动与持久化冷卡均通过。
- 源码迁移后旧测试夹具缺失的bridge回调补齐；队列UI断言等待实际提交后再检查，未改变业务或放宽断言。

视觉自检：默认浅色预览消息区文字清楚，三栏边界与空间结构正常；深色390px消息标准件无横向裁切。原生Electron全链路、Windows原生、真实供应商与输入法未在本波运行；修改的native E2E选择器不能冒充已执行。

证据：本机工程收尾记录 `2026-12-29-Clew-UI-Foundation/Wave2`，含日志、截图、STDIO结果和SHA256清单。最终统一独立两遍审计尚未进行。
