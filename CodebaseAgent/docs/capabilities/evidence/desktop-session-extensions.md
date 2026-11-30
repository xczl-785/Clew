# 桌面的项目技能与会话子代理入口

## 当前行为

- `＋ → 查看技能` 读取当前项目的技能目录：名称、摘要、来源与启用状态。这里是查阅，不会把文字冒充一个经过身份校验的显式技能选择。桌面输入的 `@` 仍旧只找项目路径；不新增技能命令、管理或运行入口。
- 当前这一条已保存的父会话有可归属的子记录，顶栏才显示「子代理」。打开后可查看直接子记录和保存的历史，Esc 先返回列表、再关闭，关闭还原入口焦点。没有子记录时不占顶栏；初查失败在当前对话内给出重试，未加载、失败与明确空列表不混同。已确认的列表若刷新失败，保留前次信息并在面板说明失败。
- 空白草稿不查子目录；只查看当前已选项目/父会话，旧响应不串到另一条会话。选择父会话时读取；本地真实创建/关闭子方的工具输出可触发重读，相关回合收尾有一次兜底，流式增量和普通回合不读取。重入或面板手动刷新可见其他客户端写入，不做持续扫描或后台实时调度。
- 按需复用 `desktop-data skills / childAgents / childHistory`。列表是现有持久状态，不声称「正在运行」；查看不消耗模型、不中止、不接手、不改历史。Rust、IPC 和权限边界未改，参见[原扩展证据](desktop-extensions.md)。

## 参考依据

- [Codex 桌面更新](https://learn.chatgpt.com/docs/changelog?type=chatgpt-desktop-app)记录技能建议位于输入域；[应用子代理指引](https://learn.chatgpt.com/docs/agent-configuration/subagents?surface=app#managing-subagents)以当前主会话活动进入子记录。借入口归属，不承诺平台几何或实时控制等能力等价。
- DSH 官方源码 `841f76d3`：[Session 子代理区](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/client/ui-subagent/src/client/SubagentsSection.tsx#L95-L133)用当前 Session 的侧面板展示实际记录或失败，[技能](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/client/ui-skill/src/client/index.ts#L167-L185)由当前会话的输入域给出 `/` 候选。没有把 DSH 的功能或端侧截图当作 CBA 的实际证据。
- CBA TUI 真正的 `$` 选择对应[技能契约](../../contracts/SKILLS_CONTRACT.md)的结构化身份；现有桌面 Start/Steer 仅传文本，合并入口不改变此语义。[子代理协作能力](../subagents.md)与只读历史展示不是同一个作用域。

## 验证入口

| 层次 | 场景 |
| --- | --- |
| macOS Chrome：构建后的隔离 renderer，`node src/renderer/browser-check.mjs` | 检查侧栏无两项、空白草稿不读子目录；两个父会话间迟到回复不串线；首读/刷新失败可重试；45 次流式更新不触发扫描；持久目录更新后运行中出现入口；正确父/子历史、Esc 返回及焦点。修改前先在旧版上确认“Skills 不应常驻”断言红。 |
| Node：`node --test src/renderer/session.test.mjs` | 区分普通输出、匹配协作输出与去重后的回合终态；外来文本不作为已保存子记录。 |
| Rust：`cargo test --offline --bin codebase-agent desktop_extensions` | 合成真实线程文件核验父/子/项目隔离、持 writer 时只读不改字节，以及真实技能目录不泄露正文/路径。 |
| Electron 独立验收入口：`desktop/test/e2e/desktop-check.mjs` | 使用有效父/子 JSONL 测试「＋ → 查看技能」、切到另一持久父会话不能看到该子记录、切回可读取、继承的私有背景不出现在 UI，文件字节不变。此处只是测试入口，是否已真窗执行以及平台/构建以独立验收为准。 |

不使用用户历史、真实账号或付费模型。没有凭本轮 Chrome 或代码证据推定 Windows/macOS 打包行为已通过。
