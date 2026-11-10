/* Isolated fictional design fixtures. No live logs, credentials, or production state. */
window.SUBAGENT_FIXTURES = {
  "main": {
    "title": "独立压缩：任务结构与 /compact",
    "model": "GPT-6.1 · Codex",
    "context": "64% · 81,920 / 128,000 tokens",
    "permission": "向我申请",
    "draft": "先把协作过程和各子方结论核对清楚，再看下一步。",
    "messages": [
      {
        "type": "user",
        "text": "按照确认的计划完成独立压缩：先重构普通任务，统一生命周期，再接 /compact。保留普通对话的插话和取消语义。"
      },
      {
        "type": "assistant",
        "text": "先统一任务生命周期，再接入 /compact。目录、TUI 和回归分别核对。"
      },
      {
        "type": "tool",
        "name": "read_file",
        "status": "success",
        "text": "读取已确认的实施顺序",
        "args": "docs/practice/session-task-compaction-plan.md",
        "output": "S1–S3：普通任务共用 runner，压缩机制返回已持久化的 receipt。\nS4：增加独立 Compact 分类与结果。\nS5：/compact 本地动作、统一 FIFO、输入 Queue、取消恢复。\n边界：不实现自动替换旧任务，不让命令文本进入模型用户输入。"
      },
      {
        "type": "checkpoint",
        "text": "上下文已压缩 · 保留结构段结论"
      },
      {
        "type": "process",
        "text": "tui_review 发现后到输入越过已排队 Compact 的反例，正在核对关闭窗口。"
      },
      {
        "type": "assistant",
        "text": "已定位 FIFO 问题，接下来核对取消与恢复。回归子方报告的编译失败尚未解决。"
      }
    ]
  },
  "agents": [
    {
      "id": "fixture-agent-catalog",
      "name": "catalog_ownership",
      "label": "目录归属核对",
      "task": "核对会话查找、标题与删除的目录归属边界；只读检查，不修改源码。",
      "model": "GPT-6.1 · Codex",
      "state": "running",
      "loaded": true,
      "lastActivity": "刚刚 · 正在核对 ConversationCatalog 调用方",
      "summary": "已确认完整会话 ID 从受管分区定位；正在核对标题与删除是否沿用同一目录校验。",
      "thread": [
        {
          "type": "user",
          "text": "请限定检查会话目录归属：按 ID 恢复、标题生成、改名、删除。报告具体反例与来源，不改文件。"
        },
        {
          "type": "process",
          "text": "先看 ConversationCatalog 的查找与路径校验，再追到应用入口；不扩展到完整权限审计。"
        },
        {
          "type": "tool",
          "name": "search_text",
          "status": "success",
          "text": "定位受管目录与调用链",
          "args": "src/ ? ConversationCatalog / find_thread / title / rename / delete",
          "output": "src/conversation_catalog.rs\n  resolve_thread：按完整 ID 跨受管工作区分区定位根日志。\n  title / rename / delete：操作前校验路径属于当前目录。\nsrc/main.rs\n  恢复目标先解析，再按保存的仓库装配运行环境。\nsrc/conversation_title.rs\n  标题任务由普通回答完成路径触发。"
        },
        {
          "type": "assistant",
          "text": "目前没有发现按 ID 查找退回路径参数的分支。接下来核对两处调用方：标题任务是否只接普通回答、删除是否始终经过 Catalog。"
        },
        {
          "type": "tool",
          "name": "read_file",
          "status": "running",
          "text": "检查标题与删除的入口条件",
          "args": "src/conversation_title.rs；src/main.rs；src/tui.rs",
          "output": "已取得标题入口，正在对照删除操作的 Catalog 调用。尚未形成最终结论。"
        }
      ],
      "brief": "会话查找、标题与删除的目录归属"
    },
    {
      "id": "fixture-agent-tui",
      "name": "tui_review",
      "label": "TUI 接续审查",
      "task": "只读检查 /compact、本地动作 FIFO、输入 Queue 与取消恢复。",
      "model": "GPT-6 Astra · High",
      "state": "idle",
      "loaded": true,
      "lastActivity": "2 分钟前 · 已提交审查结论",
      "summary": "发现并交回关闭窗口的 FIFO 反例；其余重点为成功不造助手回答、失败保留队列、取消恢复草稿。",
      "thread": [
        {
          "type": "user",
          "text": "核对 TUI 闭环，重点找真实输入丢失或顺序错误；不跑全量测试，不改代码。"
        },
        {
          "type": "process",
          "text": "沿 slash 解析、动作分派、队列和 finish_turn 逐步核对。区分普通取消的既有 Steer 补救与 Compact 的只排队输入。"
        },
        {
          "type": "tool",
          "name": "read_file",
          "status": "success",
          "text": "展开输入接续核对记录",
          "args": "src/tui.rs；src/tui/steering.rs；src/tui/pending_inputs.rs",
          "output": "01  空闲输入 /compact：必须解析为本地动作。\n02  命令文本不能形成 UserMessage。\n03  普通任务忙时 Enter：明确提示忙并保留命令草稿。\n04  普通任务忙时 Tab：将 Compact 加入类型化队列。\n05  动作接纳后、TurnStarted 前：界面已占据派发状态。\n06  Compact 期间 Enter 普通输入：Queue。\n07  Compact 期间 Tab 普通输入：Queue。\n08  核心拒绝插话：仅 Compact 的暂不可插话转 Queue。\n09  重复输入：不自动重新提交。\n10  过期回执：不能确认另一任务的输入。\n11  成功：按队列顺序接续。\n12  失败：保留待发项，暂停自动派发。\n13  取消：恢复原编辑器引用与 Skills 选择。\n14  普通取消的未落盘 Steer 补救：保留既有语义。\n15  Compact 完成：不创建虚假 FinalAnswer。\n16  Compact 完成：不触发普通回答标题生成。\n17  恢复：有 Compact 活动与终态，没有伪用户问题。\n18  发现反例：先 Tab 排 Compact，再在旧任务关闭窗口 Enter 输入。\n19  若后者进入 scheduled_starts 且优先派发，会越过 Compact。\n20  建议：关闭窗口 Start 进入公共 FIFO，保留输入 ID 和编辑器副本。\n21  该修复不要求改变普通取消时合并 Steer 的优先补救。\n22  核对到此收束，未执行命令、编译或真实模型请求。"
        },
        {
          "type": "assistant",
          "text": "阻塞反例已定位：旧任务关闭后，NoActiveTurn 形成的普通 Start 可能从 scheduled_starts 越过更早的 Compact。建议仅将这个 Start 放入公共队尾，普通取消的 Steer 补救保持原路径。"
        },
        {
          "type": "assistant",
          "text": "审查结果已交回主方。我已停止检查，等待后续明确任务；没有自行修改代码或启动下一轮测试。"
        }
      ],
      "brief": "/compact 的队列顺序与取消恢复"
    },
    {
      "id": "fixture-agent-regression",
      "name": "regression_checks",
      "label": "回归验证",
      "task": "验证普通输入、自动压缩与独立 Compact 的组合边界；遇到前置编译失败先报告。",
      "model": "GPT-6.1 · Codex",
      "state": "failed",
      "loaded": true,
      "lastActivity": "4 分钟前 · 焦点测试未进入执行",
      "summary": "测试 fixture 缺少 task_kind，编译失败；这不能证明压缩行为失败，也不能宣称测试通过。",
      "thread": [
        {
          "type": "user",
          "text": "先验证独立压缩的成功、取消、失败恢复，再看原普通输入语义。不要并行运行 Cargo，也不要调用真实模型。"
        },
        {
          "type": "process",
          "text": "已取得单独验证窗口。准备执行最小测试；如果构建前置条件失败，就保留错误来源并返回主方。"
        },
        {
          "type": "tool",
          "name": "run_command",
          "status": "failed",
          "text": "焦点测试在编译阶段停止",
          "args": "cargo test --test manual_compaction",
          "output": "error[E0063]: missing field `task_kind` in initializer of `ThreadEvent`\n  --> tests/support/compaction_fixture.rs:42\n   |\n42 |     ThreadEvent::TurnStarted { }\n   |     ^^^^^^^^^^^^^^^^^^^^^^^^ missing `task_kind`\n\nerror: could not compile test fixture\n退出码：101。没有测试用例进入运行。文件路径与诊断为模拟内容。"
        },
        {
          "type": "error",
          "text": "验证未完成：测试 fixture 尚未跟随任务类型字段迁移。失败发生在编译阶段，不能据此判断 Compact 的运行结果。"
        },
        {
          "type": "assistant",
          "text": "已将缺失字段及来源交回主方，没有扩大修改范围或自动重试。界面只保留本次验证记录；后续执行需由主方另行安排。"
        }
      ],
      "brief": "普通对话与独立压缩的组合回归"
    },
    {
      "id": "fixture-agent-history",
      "name": "context_mechanism",
      "label": "压缩机制历史记录",
      "task": "此前核对共享压缩阶段的候选、checkpoint 与 History 替换顺序。",
      "model": "GPT-6 Astra · High",
      "state": "unloaded",
      "loaded": false,
      "lastActivity": "昨天 18:42 · 历史可读，运行实例未加载",
      "summary": "历史结论可查看；当前没有活跃 Session，不代表失败或永久关闭。",
      "thread": [
        {
          "type": "user",
          "text": "只核对压缩机制的责任边界：失败、取消与 checkpoint 提交顺序。不要新增任务类型或 UI。"
        },
        {
          "type": "tool",
          "name": "read_file",
          "status": "success",
          "text": "读取共享机制与终态边界",
          "args": "src/agent/context_compaction.rs；src/agent/turn_context.rs；src/agent/tasks.rs",
          "output": "compact_context：生成候选 → 容量与有效缩减校验 → checkpoint 持久化 → 安装 History。\nturn_context：自动阈值判断与请求容量门禁。\nrunner：开始与唯一终态。\n共享机制返回已持久化 CompactionReceipt，不单独提交 Turn 终态。"
        },
        {
          "type": "checkpoint",
          "name": "历史上下文检查点",
          "text": "模拟检查点 #16：保留已记录未采样的协作输入、Skills 清单与 World State；不回滚已落盘的事实。"
        },
        {
          "type": "assistant",
          "text": "已交回边界结论：提交前取消可以丢弃候选；同步写入后应先解决持久结果。失败不重新采样，不建立第二个 History 所有者。"
        },
        {
          "type": "process",
          "text": "以下为历史记录展示。运行实例已卸载；查看此对话不会恢复执行、重建模型连接或重放工具。"
        }
      ],
      "brief": "压缩与 checkpoint 的提交顺序"
    },
    {
      "id": "fixture-agent-closing",
      "name": "input_boundary_review",
      "label": "输入边界核对",
      "task": "完成启动窗口与取消边界核对，当前等待关闭收尾。",
      "model": "GPT-6.1 · Codex",
      "state": "closing",
      "loaded": true,
      "lastActivity": "30 秒前 · 关闭标记已记录，等待现有执行收束",
      "summary": "不再接纳新任务；关闭尚未完成。已确认事实保留，不能将此状态显示为空闲。",
      "thread": [
        {
          "type": "user",
          "text": "核对从动作接纳到开始事件之间的输入去向，检查取消是否可能清空已经恢复的草稿。"
        },
        {
          "type": "tool",
          "name": "read_file",
          "status": "success",
          "text": "检查输入事件与收尾顺序",
          "args": "src/tui.rs；src/tui/steering.rs",
          "output": "派发状态应在 Future 首次 poll 前建立。\n终态收尾前排空已到达回执和缓冲事件。\nEsc 的缓冲事件须在运行中消费，避免返回空闲后清空刚恢复的草稿。"
        },
        {
          "type": "assistant",
          "text": "检查结论已提交：取消按钮和终态不是同一时刻；恢复草稿必须以最终回执为准，不能在按下 Esc 时冻结待恢复列表。"
        },
        {
          "type": "process",
          "text": "来源：模拟生命周期状态。主方已提出关闭；正在等待当前只读调用收束，不接收后续输入，也不启动新工具。"
        }
      ],
      "brief": "启动窗口与取消边界"
    },
    {
      "id": "fixture-agent-unavailable",
      "name": "legacy_restore_audit",
      "label": "旧恢复核对记录",
      "task": "历史索引记录：核对恢复投影与旧日志兼容性；当前无法读取子对话。",
      "model": "GPT-6 Astra · High（历史索引）",
      "state": "unavailable",
      "loaded": false,
      "lastActivity": "历史索引 · 记录不可读",
      "summary": "索引可见，但根日志无法读取；最后状态未知。不能当作空会话或已成功完成。",
      "thread": [
        {
          "type": "process",
          "text": "来源：模拟的只读目录索引。可确认子方名称与曾经分配的任务；以下为读取诊断，不是恢复出的真实聊天正文。"
        },
        {
          "type": "tool",
          "name": "inspect_conversation",
          "status": "failed",
          "text": "无法取得历史对话正文",
          "args": "模拟路径：threads/workspace-demo/legacy-restore-audit.jsonl",
          "output": "无法读取受管对话日志：文件不存在。\n索引条目保留，聊天正文与最后终态不可确认。\n未尝试其他路径，没有创建空日志，没有恢复 Session。"
        },
        {
          "type": "error",
          "text": "历史不可读：模拟日志文件不存在。此处没有可展示的用户消息、助手结果或活动明细；不能推断该子方已完成。"
        },
        {
          "type": "process",
          "text": "只读界面保留诊断供核对，不提供重试执行、继续任务或重新派工操作。查看本条目不会启动任何后台工作。"
        }
      ],
      "brief": "旧日志的恢复兼容性"
    }
  ]
};
