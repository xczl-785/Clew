# 桌面的项目技能与会话子代理入口

## 当前行为

- `＋ → 查看技能` 读取当前项目的只读目录：名称、摘要、来源与启用状态。当前空闲草稿可通过「插入」在光标处放入普通 `$name` 文字，等同手打；不会发送、绑定包身份或提前授权。仅当目录完整且无未读诊断、整个目录里的名称唯一、技能启用并且名称满足现有 ASCII 规则且未达投影截断边界时提供按钮。搜索过滤不能解除重名；运行中仅浏览，迟到数据不能取代另一条草稿。桌面 `@` 仍只找项目路径，本入口不是 DSH 的 `/` 或 Codex 的 `@` 技能选择。
- 当前这一条已保存的父会话有可归属的子记录，顶栏才显示「子代理」。打开后可查看直接子记录和保存的历史；同名时才用短 ID 区分记录，短 ID 冲突时用完整 ID。读取始终提交准确的项目、父 ID 和完整子 ID。Esc 先返回列表、再关闭，关闭还原入口焦点。没有子记录时不占顶栏；初查失败在当前对话内给出重试，未加载、失败与明确空列表不混同。已确认的列表若刷新失败，明确标记为上次成功的记录，仍可按完整 ID 打开历史。
- 空白草稿不查子目录；只查看当前已选项目/父会话，旧响应不串到另一条会话。选择父会话时读取；本地真实创建/关闭子方的工具输出可触发重读，相关回合收尾有一次兜底，流式增量和普通回合不读取。重入或面板手动刷新可见其他客户端写入，不做持续扫描或后台实时调度。
- 按需复用 `desktop-data skills / childAgents / childHistory`。列表是现有持久状态，不声称「正在运行」；查看不消耗模型、不中止、不接手、不改历史。Rust、IPC 和权限边界未改，参见[原扩展证据](desktop-extensions.md)。

## 参考依据

- [Codex 桌面更新](https://learn.chatgpt.com/docs/changelog?type=chatgpt-desktop-app)记录技能建议位于输入域；[应用子代理指引](https://learn.chatgpt.com/docs/agent-configuration/subagents?surface=app#managing-subagents)以当前主会话活动进入子记录。借入口归属，不承诺平台几何或实时控制等能力等价。
- DSH 官方源码 `841f76d3`：[Session 子代理区](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/client/ui-subagent/src/client/SubagentsSection.tsx#L95-L133)用当前 Session 的侧面板展示实际记录或失败，[技能](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/client/ui-skill/src/client/index.ts#L167-L185)由当前会话的输入域给出 `/` 候选。没有把 DSH 的功能或端侧截图当作 CBA 的实际证据。
- CBA TUI 真正的 `$` 选择对应[技能契约](../../contracts/SKILLS_CONTRACT.md)的结构化身份；现有桌面 Start/Steer 仅传文本，手打 `$name` 仍沿原名称解析；不将浏览条目冒充身份绑定。[子代理协作能力](../subagents.md)与只读历史展示不是同一个作用域。

## 验证入口

| 层次 | 场景 |
| --- | --- |
| macOS Chrome：构建后的隔离 renderer，`node src/renderer/browser-check.mjs` | 检查侧栏无两项；插入与手打的普通 `$name` 相同、不启动/插话，完整性、重名、禁用和工作中限制、跨草稿延迟；空白草稿不读子目录；两个父会话间迟到回复不串线；首读失败与零子不同；刷新失败保留标明的旧快照且可重试；同名同模型/状态记录各自按完整 ID 打开，并校验实际 renderer API 参数；45 次流式更新不触发扫描；持久目录更新后运行中出现入口；正确父/子历史、Esc 返回及焦点。修改前先在旧版上确认“Skills 不应常驻”断言红。 |
| Node：`node --test src/renderer/session.test.mjs` | 区分普通输出、匹配协作输出与去重后的回合终态；外来文本不作为已保存子记录。 |
| Rust：`cargo test --offline --test skills_runtime` 与 `cargo test --offline --lib skills::input::tests` | 原始技能引擎的正文加载、错误和 Markdown 上下文守卫；证明插入的文字仍交给现有语义，不替代浏览器无请求验证。 |
| Rust：`cargo test --offline --bin codebase-agent desktop_extensions` | 合成真实线程文件核验父/子/项目隔离、持 writer 时只读不改字节，以及真实技能目录不泄露正文/路径。 |
| Electron 独立验收入口：`desktop/test/e2e/desktop-check.mjs` | 使用有效父/子 JSONL 测试「＋ → 查看技能」、切到另一持久父会话不能看到该子记录、切回可读取、继承的私有背景不出现在 UI，文件字节不变。此处只是测试入口，是否已真窗执行以及平台/构建以独立验收为准。 |

补充边界验证：修改前同名按钮的唯一标识查找失败；修正后 Chrome 24 案、输入栏 8 案、本地技能引擎 11 案、纯文本解析 4 案通过。以另一个隔离 HOME 运行真实 `desktop-data`：同名两项各以完整 ID 返回不同历史，另一个父会话不能读取，已知空和目录无法读取走不同 IPC 结果，子记录字节不变。

不使用用户历史、真实账号或付费模型。Chrome 与真实 Mac 实包分别计证，不外推 Windows。

## 最终 GUI 包独立实操（macOS arm64）

整合源 `7fc1aa0e18cc93266a8fca2a531e40f342b4cb90`，asar `79f660e12cdc47ea1b35d99949fdcf16164f5eb0e1544e3e820df654eaeb987e`，随包 Rust `fc2a512f38b52cd3bce88d058abe290e848a0c3dbad2587ab7a419d31e60acca`，本地签名检查通过。这个构建同时装入模型／权限菜单及 Windows 窗口代码；实机仍是 Mac，启动地址和 DOM 均无 Windows 叠加标记。

| 核验 | 真实 Mac 窗口证据 |
| --- | --- |
| [输入栏查看并插入](desktop-session-extensions-images/01-project-skill-can-insert.png) | 插入只改变当前未发送输入框、返回输入焦点；未建持久线程、未发模型、没有修改权限或触发审批。见[草稿状态](desktop-session-extensions-images/02-draft-only-after-activation.png)。 |
| 手写与插入 | 分别发出两次，生成不同真实会话 ID。原始提交文案一致，Rust 持久记录里的 `SkillContexts` 内容一致，发送给合成服务的技能上下文也一致。共享 Ask 配置字节不变。 |
| [同名子记录](desktop-session-extensions-images/03-two-same-name-different-records.png) | 同一父会话的两个有效合成持久文件分别显示[各自](desktop-session-extensions-images/04-duplicate-record-1.png)的[历史](desktop-session-extensions-images/04-duplicate-record-2.png)。Esc 回到准确条目；另一个父会话没有入口；子文件字节不变，未调度子代理，继承的背景未展示。 |

从 `desktop` 运行 `node test/e2e/desktop-extensions-identity-check.mjs --fixtures "$PWD/test/e2e" --packaged <本地 Mac App 的 Contents/MacOS/CBA Desktop 可执行文件> --artifacts <独立截图目录>`；先设置存在且隔离的绝对 `CBA_QA_TMPDIR`。真窗验证三组。目录错误与明确零子、上次成功快照在刷新失败时留存并标注，是 Chrome 注入故障和实际 Rust 数据接口的分层验证，不声称在这个实包里破坏目录或演练真实授权失败。
