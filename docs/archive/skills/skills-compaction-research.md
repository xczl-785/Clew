# Skill 正文与压缩：方案依据

> 历史材料：本实践已于 2026-10-27 结束。下文保留当时方案与取舍，不是当前实施指令；现行行为见 [Skills 规则](../../../capabilities/skills-local-packages.md#行为规则)，交付边界见[收口记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-27-skills-practice-closure.md)。

2026-10-26，external-exploration。问题：如何避免压缩后方法丢失，同时控制上下文占用并保持持久恢复一致。研究仅静态阅读与外部资料检索，没有实现或运行压缩测试。用户最终确认“保留有界使用清单、清理失效项、按需读最新版”；现行目标规则见 [Skills 接入规则](../../../capabilities/skills-local-packages.md#行为规则)。下文旧方案只保留决策依据，不是实施指令。

## 外部经验

- [Agent Skills 接入指南](https://agentskills.io/client-implementation/adding-skills-support#protect-skill-content-from-context-compaction)：建议标识已加载内容并免于裁剪。可借鉴结构化标记，不直接采纳无限累积或名称覆盖等无关建议。
- [Anthropic 官方说明，2026-06-18](https://claude.com/resources/articles/steering-claude-code-skills-hooks-rules-subagents-and-more)：Claude Code 压缩后在共享预算内重新注入已调用 Skill，先丢最旧项。说明保护可以有预算；未据此推断具体 token 数、内容版本或内部实现。

## 本地 Codex 证据

版本沿用功能清单的 235e145d4b9。CodeGraph 数据库无法打开，采用定向源码读取。指定的 gpt-6.1-sol 子审查因模型容量不可用而失败，以下核对由主 Agent 完成。

- `core/src/context/contextual_user_message.rs:29` 将 Skill prompt 标为 contextual user fragment；`event_mapping.rs` 的用户消息解析排除该类内容。
- `core/src/compact.rs:407` 本地路径用真实用户消息和摘要构造替代历史；`compacted_user_message` 经上述用户消息解析。因此不能因显式 Skill 使用 user role 就声称它会原样保留。
- `core/src/compact_remote_v2.rs:529` 远端 v2 的明文保留规则选择真实用户/Hook 等消息；特殊 client-authored developer 或 standalone tool output 受功能开关约束。`compact_retained_tool_outputs.rs` 要求无 call_id、有 name 且标记 client_authored，不等于保留所有普通读取结果。替代历史还有保留预算。
- `core/src/compact_remote_v2_installation.rs:205` 与本地替换路径重建初始上下文/world state；`ext/skills/src/world_state.rs` 提供候选清单及状态。这不等于恢复全部已读 SKILL.md 正文。
- 这些客户端路径不能证明远端不透明 compaction 内容完全忘记 Skill，也不能证明完整原文保留。准确结论是：所核对路径没有提供“当前 Turn 显式 Skill 正文无损固定保留”的同等保证。来源、特性和压缩模式影响结果。

## 未采纳方案及取舍

原推荐拟给成功接纳正文建立版本快照，压缩后原样恢复本 Turn 显式方法。该方案已否决：Turn 不等于业务任务边界，只保护显式方法不一致，固定正文占用不可压缩预算，工程也没有冻结旧方法版本的需求。共享预算内重注入虽然更灵活，仍增加正文保留策略；本次亦不采用。

现有 `src/agent/turn_context.rs` 已有“摘要 + 未采样协作输入”的 replacement 路径，可借其组装/校验/提交顺序，新增的只是结构化使用清单；Skill 语义不混入协作输入类别，也不让独立缓存成为第二事实来源。工具正文可以参与摘要，不留下失去 call 的孤立 Output。

最终选择只保留有界使用线索：减少上下文占用，重读默认取最新文件，并明确告知模型全文未保证保留。代价是模型仍需判断并及时重读，不能宣称宿主保证方法始终完整可见；真实任务验证负责观察这一效果。旧正文自然留在历史中，仅用于事实追溯，不建设旧版本恢复入口。
