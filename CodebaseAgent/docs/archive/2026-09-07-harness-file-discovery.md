# Harness 与文件发现验证快照

| 字段 | 值 |
| --- | --- |
| Role | 2026-09-07 实现与验证事实的固定截止快照 |
| State | closed / traceback-only；关闭的是本份记录，不是 M4 验收 |
| Truth sources | 当时工作区实现、确定性测试、会话中的 CGraph Trace 分析与用户决定 |
| Downstream target | 阶段复盘与变更来源追溯 |
| Exit condition | 本轮实现和确定性验证完成，记录截止到提交前 |
| Post-exit disposition | 保留历史记录；新证据写入对应当前事实来源，不续写本快照 |

当前阶段、待验证项和下一动作以 [STATUS](../STATUS.md) 为准；行为以 [契约](../contracts/BEHAVIOR_CONTRACT.md) 为准。

## 事件与证据

- M4.0 的连续交互、滚动和持久 Thread 恢复已由学习者走查接受；托管 TUI 后续补足启动、会话管理和基础滚动。
- C++ C2 的一次既有真实 Trace 使用 6 个 Step、13 次工具调用。这个样本不能单独决定通用默认值。
- CGraph 开放式概览样本完成 14 次目录列举、2 次 README 读取，全部成功且未截断；第 5 个 Step 请求的 5 次调用被旧 16 次工具门禁整体拒绝。此样本证明旧门禁会打断合法探索，不证明所有目录列举都必要。
- 用户决定移除 8 次模型请求 / 16 次工具调用门禁。实现移除计数停止条件，以独立 ContextLimit 封装原有 256 KiB 规范请求 JSON 字节边界。此值不是 token 数，也未按 Provider 窗口校准。
- 用户授权补充递归文件发现与工具隔离。新增 find_files，保留单层 list_files；两个发现工具支持 offset / next_offset，条数和字节裁剪后都按实际返回数续读。Harness 不增加具体工具名或分页分支。

## 验证结果

| 目标 | 证据 |
| --- | --- |
| 超过旧次数仍可完成，容量超限仍保留完整批次 | `tests/turn_continuation.rs` |
| 请求字节精确边界 | `src/agent/context_limit.rs` 单元测试 |
| 旧次数失败日志仍可恢复 | `tests/m3_3_context_compaction.rs` |
| 递归过滤、安全拒绝、链接跳过、超过 500 项分页、32 KiB 后无遗漏续读 | `tests/repository_tools.rs` |
| 工具定义传入模型，新工具输出进入 History，替换全部工具仍可完成 | `tests/model_tool_specs.rs` |

执行 `cargo fmt`、`cargo fmt --check`、`git diff --check`，相关测试通过。全量测试中 Windows 文件符号链接测试 `allows_internal_symlinks_and_rejects_external_symlinks` 曾因权限不足（OS error 1314）失败；显式跳过该项后其余测试通过。随后补充的工具替换测试也单独通过。

验证曾使用 `--target-dir target/termination-check` 避免覆盖被占用的程序；之后普通 `cargo build` 成功更新默认产物。临时构建目录不是新的日常启动方式。此次实现未调用真实模型、未修改 CGraph 或 Codex 仓库。

截止记录时，尚未收到改进后的真实 Provider 测试结果；不能据确定性测试声称回答质量提高、上下文阈值合理或 M4.1-M4.3 已验收。

## 文档治理处理

| 主题 | 处理 | 结果 |
| --- | --- | --- |
| STATUS 累积实现与验证流水 | auto-fix | fixed-now：历史事实迁入本快照，当前入口仅保留阶段、门禁和开放决定 |
| 计划残留 Token / 多会话旧措辞 | auto-fix | fixed-now：对齐已确认的字节容量与托管会话行为 |
| M1-M3 历史提到旧次数和三个工具 | safe-isolation | safe-isolated：保留历史语义与既有 traceback-only 标记，不按新实现改写过去 |
| 新 archive 子树与引用 | auto-fix | fixed-now：增加目录索引和来源路由 |
| 真实测试与学习者复核未完成 | safe-isolation | safe-isolated：继续保留在 STATUS 的开放门禁，未归档为已验收 |
| Provider 精确计量、自动压缩、M5/M6 | auto-fix | deferred-with-condition：触发条件仍由 STATUS / PRACTICE_PLAN 保存 |

治理范围为根 README/AGENTS 路由、docs 全部 Markdown 和 fixture 文档入口；不治理外部目标仓库，不归档运行中的 Thread 日志。
