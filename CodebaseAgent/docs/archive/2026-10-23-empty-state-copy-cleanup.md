# 2026-10-23 空会话引导文案清理

用户要求移除截图中的“从一个问题开始，理解这份代码。”及“在底部输入问题；/sessions 查看历史会话。”，为后续产品转型清理不适合的描述。本次保留`◇ CodebaseAgent`品牌标题，没有补入未经确定的新定位文案。

## 链路及删除范围

`src/tui.rs::draw_terminal` → `src/tui/rendering.rs::draw` → `draw_body` → 空会话分支。该分支只向终端绘制，不写入Conversation、History、持久文件或模型Prompt。

- 删除`draw_body`中两行文案及专属分隔空行，空态保留品牌标题。
- 删除`locales/render.schema.json`中的`render-welcome-title`、`render-welcome-help`，同步移除简体、繁体、英文`render.ftl`的两条资源。
- 类型化消息函数由`build.rs`生成到`OUT_DIR/messages.rs`，`src/i18n/mod.rs`引入；重新构建自动移除，不手改生成文件。
- 安装器使用独立`locales/installer/messages.json`，不属于本链路。`/sessions`功能及其他入口提示保持有效。
- 顺手纠正界面契约耗时说明中“当前不提供语言切换”的过时描述，链接到已交付的界面语言规则。

## 后续转型核对点

以下是仍存在的独立来源，不属于本次两行文案的运行依赖；产品转型范围明确后再处理：

| 来源 | 内容与归属 |
| --- | --- |
| `interaction-redesign/INTERACTION.md`空白新会话章节 | 旧独立设计中的欢迎与输入引导 |
| `interaction-redesign/prototype/app.js`空态、`prototype/fixtures.js`示例 | 旧H5交互原型及模拟数据，未被Rust产品加载 |
| README、MISSION及运行时Agent指令 | 现有代码理解产品定位及行为；不能从删除欢迎语推断整体转型已获定义 |

历史调研、旧原型和交付快照不批量改写为新产品定位；后续须分别决定保留为历史、退役或迁移。当前有效产品代码和资源已无这两条消息键的引用。

后续清理（同日）：用户明确同意一起清理旧独立原型。已将`prototype/app.js`空态改为仅品牌，移除废弃标题/段落的样式，`fixtures.js`空态演示说明改为布局检查说明；同步INTERACTION、PLAN及独立任务状态。上述表格前两项中的空态引导已处理，其他模拟业务数据及产品整体定位未改写。两份JS语法、三种宽度的无头浏览器空态检查及场景往返通过，无页面错误；原型旧阶段不因此重启。

## 验证

- `cargo test --locked --bin codebase-agent tui::`：247通过，0失败，5项既有忽略。
- `cargo test --locked --offline --lib i18n::`：7通过，0失败；覆盖所有剩余消息的三语格式化与资源契约。
- `cargo fmt -- --check`及`git diff --check`通过；构建期三语/schema校验通过，定向检索确认两条消息键已无残留引用。
- 独立轻量复核通过；`scripts/dev-install.ps1 -Language zh-Hans`构建并更新本机debug程序成功。
- 未调用真实模型，自动绘制测试不代替用户实际终端体验。
