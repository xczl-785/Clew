# bounded-repository-access

## Quick Read

- **id**: `bounded-repository-access`
- **name**: 有界只读仓库访问
- **summary**: 将代码证据获取限制在一个规范化调用目录内（缺省绑定仓库），并控制每次工具输出规模。
- **scope**: 包含 Repository Binding、路径复验、有效权限拒读以及 list/find/search/read；不包含写入、Shell、Git、LSP、AST 或对抗性 TOCTOU 防护。
- **entry_points**:
  - `RepositoryBinding::new`
  - `RepositoryAccess::resolve`
  - `ToolRegistry::execute`
- **shared_with**:
  - `agent-runtime`
  - `durable-thread-recovery`
- **check_on_change**:
  - `RR-001`、`RR-002`、`RR-003`：仓库绑定、canonicalization 或 escaping 判定变化。
  - `RR-004`、`RR-005`：工具输入、输出限制或失败分类变化。
  - `RR-006`：只读边界或安全契约变化。
- **last_verified**: 2026-10-29

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `RepositoryBinding::new` | Session 绑定用户指定仓库根目录 | `src/repository/mod.rs` — `RepositoryBinding::new` | 要求根存在且为目录，并保存规范化根 |
| `RepositoryAccess::resolve` | 工具解析相对目标路径 | `src/repository/mod.rs` — `RepositoryAccess::resolve` | 解析符号链接后重新验证根内边界和真实目标的有效权限 |
| `ToolRegistry::prepare` | Agent 执行模型提出的工具名称与参数 | `src/tools/mod.rs` — `ToolExecutor for ToolRegistry::prepare` | 四个已注册只读工具声明 Shared，并准备独立任务；调度规则见 agent-runtime 的 AR-009；直接调用 execute 仍可同步运行 |

## Current Rules

### RR-001: One canonical repository boundary

RepositoryRoot 在绑定时必须存在且为目录，并被规范化。不传 `cwd` 时仍使用该根；普通应用工具可以显式指定可读绝对目录，RepositoryAccess 解析成单次目录视图，不改变会话绑定或权限。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::new`
- test: `tests/repository_binding.rs` — `binding_requires_an_existing_directory_and_canonicalizes_it`

### RR-002: Escape paths are rejected before reading

绝对文件参数和包含 `..` 的路径被拒绝；已有符号链接解析后必须仍位于当次规范化目录内。根内链接允许，根外链接拒绝。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`, `normalize_relative_path`
- tests: `tests/repository_binding.rs` — `rejects_absolute_paths_and_parent_traversal_before_resolution`, `allows_internal_symlinks_and_rejects_external_symlinks`

### RR-003: Effective permissions and file limits govern reads

文件名不构成独立黑名单；权限层决定 read/deny，RepositoryAccess 对逻辑路径和真实目标执行检查。直接读取被拒绝的目标同样不会进入列举、查找和搜索结果；聚合跳过数量保留。无 deny 时元数据、环境文件和 key/pem 文件可读。二进制和超过 1 MiB 的文件被拒绝或在批量工具中跳过。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`; `src/permissions.rs` — `EffectivePermissions::can_read`; `src/tools/mod.rs` — `ToolRegistry::read_file`, `ToolRegistry::search_text`, `ToolRegistry::list_files`
- tests: `tests/repository_tools.rs` — `read_permissions_apply_without_commands_and_filter_before_pagination`, `bulk_tools_skip_denied_files_and_bound_search_matches`, `tools_reject_aliases_to_denied_targets_after_canonicalization`

### RR-004: Tool outputs are deterministic and limited

列表按路径排序且单层返回，搜索按路径和行号排序，读取保留原始行号；列表数量、搜索匹配、读取行数和包含元数据在内的最终序列化输出均有硬上限。

`find_files` 按路径字面子串及扩展名递归过滤，目录内排序、深度优先，不读取文件内容；跳过发现的符号链接、特殊条目和被拒绝路径。列表与发现通过 `offset` / `next_offset` 分页，偏移依据实际返回条目数，含字节截断。分页依赖仓库不变且过滤条件相同，不建立快照。发现工具在取得一页加一个匹配后停止，不保证全仓库扫描时间上限。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolRegistry::list_files`, `ToolRegistry::search_text`, `ToolRegistry::read_file`, `serialize_bounded`
- tests: `tests/repository_tools.rs` — `searches_literal_text_recursively_with_stable_evidence`, `search_output_limit_includes_ascii_utf8_and_json_escaped_queries`, `lists_only_one_directory_level_in_stable_order`, `list_limit_is_agent_controlled_but_strictly_bounded`; `tests/read_file_tool.rs` — `reads_an_explicit_inclusive_line_range_with_original_line_numbers`, `escaped_json_content_still_obeys_the_total_output_limit`

### RR-005: Tool errors remain model-visible data

未知工具、参数错误、路径拒绝、文件类型和大小问题被转换为稳定错误 envelope，由 Agent 作为失败 Output 记录，而不是触发未定义文件操作。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolExecutor for ToolRegistry::prepare`, `failure`, `repository_failure`
- tests: `tests/repository_tools.rs` — `registry_rejects_unknown_tools_without_repository_access`; `tests/read_file_tool.rs` — `rejects_invalid_arguments_and_a_range_starting_after_eof`

### RR-006: The path boundary does not claim adversarial TOCTOU protection

当前实现先规范化并复验路径，再通过普通文件系统 API 打开目标；它不保证抵抗另一个进程在复验与打开之间恶意替换路径组件。该限制不能被解释为目标仓库可主动配合攻击时仍然安全。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`, `RepositoryAccess::read_text`
- contract: `docs/contracts/REPOSITORY_CONTRACT.md` — `Repository safety rules`

## Impact Surface

文件发现与分页的补充证据：

- implementation: `src/tools/find_files.rs` — `ToolRegistry::find_files`；`src/tools/mod.rs` — `ToolRegistry::list_files`
- tests: `tests/repository_tools.rs` — `finds_files_recursively_with_path_and_extension_filters`, `file_discovery_pages_past_the_old_list_ceiling`, `find_files_preserves_repository_safety_and_skips_links`, `discovery_byte_truncation_can_resume_without_losing_paths`
- harness boundary: `tests/model_tool_specs.rs` — `agent_supplies_the_same_instructions_and_tool_view_to_each_model_step`, `replacing_all_repository_tools_does_not_change_the_agent_loop`

| Change area | Recheck |
| --- | --- |
| 仓库根绑定与路径解析 | `RR-001`, `RR-002`, `RR-003` |
| 工具注册、输出限制和失败分类 | `RR-004`, `RR-005` |
| 只读安全边界 | `RR-006` |
| Agent 中的工具失败处理 | [`agent-runtime`](agent-runtime.md): `AR-002`, `AR-003` |
| 注册项并发能力声明与实际执行容量 | [`agent-runtime`](agent-runtime.md): `AR-009`, `AR-014`；`src/tools/mod.rs` — `concurrency_is_local_opt_in_and_repository_tools_declare_shared` |
| Thread 恢复时的仓库复验 | [`durable-thread-recovery`](durable-thread-recovery.md): `DTR-004` |

## Shared Rules Dependency

| Shared boundary | Canonical rules |
| --- | --- |
| Call/Output 因果与工具失败回传 | [`agent-runtime`](agent-runtime.md): `AR-002`, `AR-003` |
| Thread 恢复后的绑定复验 | [`durable-thread-recovery`](durable-thread-recovery.md): `DTR-004`（依赖本能力的 `RR-001`–`RR-003`） |

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 通过 ToolExecutor 调度仓库工具 | `src/agent/mod.rs` — `Agent::run_turn` |
| CLI composition root | 根据 `--repo` 创建 RepositoryBinding 和 ToolRegistry | `src/main.rs` — `run`, `CliArguments::parse` |
| Durable thread store | 打开已有 Thread 时复用绑定并复验持久化 RepositoryRoot | `src/thread_store.rs` — `JsonlThreadStore::open` |
