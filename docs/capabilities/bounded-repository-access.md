# bounded-repository-access

## Quick Read

- **id**: `bounded-repository-access`
- **name**: 有界只读仓库访问
- **summary**: 将代码证据获取限制在一个规范化仓库根目录内，并控制每次工具输出规模。
- **scope**: 包含 Repository Binding、路径复验、敏感路径拒绝以及 list/search/read；不包含写入、Shell、Git、LSP、AST 或对抗性 TOCTOU 防护。
- **entry_points**:
  - `RepositoryBinding::new`
  - `RepositoryBinding::resolve`
  - `ToolRegistry::execute`
- **shared_with**:
  - `agent-runtime`
- **check_on_change**:
  - 绝对路径、父目录和仓库外符号链接仍被拒绝。
  - 敏感文件不被读取或批量枚举泄露。
  - 文件、行数、匹配数和总输出上限仍生效。
- **last_verified**: 2026-09-03

## Capability Summary

RepositoryBinding 是允许访问根目录及路径规则的唯一事实来源。
ToolRegistry 提供 `list_files`、`search_text` 和 `read_file`，所有操作都复用绑定边界。
工具输出具有稳定错误分类、确定排序和硬上限。
运行时绑定的目标仓库始终只读。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `RepositoryBinding::new` | Session 绑定用户指定仓库根目录 | `src/repository/mod.rs` — `RepositoryBinding::new` | 要求根存在且为目录，并保存规范化根 |
| `RepositoryBinding::resolve` | 工具解析相对目标路径 | `src/repository/mod.rs` — `RepositoryBinding::resolve` | 解析符号链接后重新验证根内边界和真实目标的敏感路径规则 |
| `ToolRegistry::execute` | Agent 执行模型提出的工具名称与参数 | `src/tools/mod.rs` — `ToolExecutor for ToolRegistry::execute` | 只分发三个已注册只读工具 |

## Current Rules

### RR-001: One canonical repository boundary

RepositoryRoot 在绑定时必须存在且为目录，并被规范化；后续工具不能自行采用另一套根目录或路径判断。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::new`
- test: `tests/repository_binding.rs` — `binding_requires_an_existing_directory_and_canonicalizes_it`

### RR-002: Escape paths are rejected before reading

绝对路径和包含 `..` 的路径被拒绝；已有符号链接解析后必须仍位于规范化根内。根内链接允许，根外链接拒绝。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::resolve`, `normalize_relative_path`
- tests: `tests/repository_binding.rs` — `rejects_absolute_paths_and_parent_traversal_before_resolution`, `allows_internal_symlinks_and_rejects_external_symlinks`

### RR-003: Sensitive and unsuitable files are bounded

版本控制元数据、环境文件和 key/pem 文件不得被工具读取；敏感规则由 Repository Binding 在词法路径和规范化后的真实路径上共同执行，仓库内别名不能绕过。二进制和超过 1 MiB 的文件被拒绝或在批量工具中跳过。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::resolve`, `RepositoryBinding::is_excluded`; `src/tools/mod.rs` — `ToolRegistry::read_file`, `ToolRegistry::search_text`, `ToolRegistry::list_files`
- tests: `tests/repository_binding.rs` — `allows_ordinary_directory_aliases_but_rejects_sensitive_targets`; `tests/read_file_tool.rs` — `rejects_sensitive_and_parent_traversal_paths_with_stable_errors`, `bounds_large_line_ranges_and_rejects_binary_files`; `tests/repository_tools.rs` — `bulk_tools_skip_sensitive_files_and_bound_search_matches`, `tools_reject_aliases_to_sensitive_targets_after_canonicalization`

### RR-004: Tool outputs are deterministic and limited

列表按路径排序且单层返回，搜索按路径和行号排序，读取保留原始行号；列表数量、搜索匹配、读取行数和包含元数据在内的最终序列化输出均有硬上限。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolRegistry::list_files`, `ToolRegistry::search_text`, `ToolRegistry::read_file`, `serialize_bounded`
- tests: `tests/repository_tools.rs` — `searches_literal_text_recursively_with_stable_evidence`, `search_output_limit_includes_ascii_utf8_and_json_escaped_queries`, `lists_only_one_directory_level_in_stable_order`, `list_limit_is_agent_controlled_but_strictly_bounded`; `tests/read_file_tool.rs` — `reads_an_explicit_inclusive_line_range_with_original_line_numbers`, `escaped_json_content_still_obeys_the_total_output_limit`

### RR-005: Tool errors remain model-visible data

未知工具、参数错误、路径拒绝、文件类型和大小问题被转换为稳定错误 envelope，由 Agent 作为失败 Output 记录，而不是触发未定义文件操作。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolExecutor for ToolRegistry::execute`, `failure`, `repository_failure`
- tests: `tests/repository_tools.rs` — `registry_rejects_unknown_tools_without_repository_access`; `tests/read_file_tool.rs` — `rejects_invalid_arguments_and_a_range_starting_after_eof`

### RR-006: The path boundary does not claim adversarial TOCTOU protection

当前实现先规范化并复验路径，再通过普通文件系统 API 打开目标；它不保证抵抗另一个进程在复验与打开之间恶意替换路径组件。该限制不能被解释为目标仓库可主动配合攻击时仍然安全。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::resolve`, `RepositoryBinding::read_text`
- contract: `docs/BEHAVIOR_CONTRACT.md` — `Repository safety rules`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| 路径解析 | 根规范化、相对路径和符号链接复验 | `tests/repository_binding.rs` — 全部命名测试 |
| 工具契约 | 参数缺省、上限、排序、截断和错误分类 | `tests/repository_tools.rs`, `tests/read_file_tool.rs` — 全部命名测试 |
| Agent 恢复路径 | 工具失败形成 Output 后仍能继续模型循环 | `tests/m1_2_tool_loop.rs` — `recoverable_tool_failure_is_recorded_and_shown_to_the_model` |
| 真实证据闭环 | fixture 搜索和读取结果能支持带行号回答 | `tests/m1_3_real_repository.rs` — `r1_searches_then_reads_real_fixture_evidence_before_answering` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Call/Output 因果关系 | ToolRegistry 只返回 ToolResult，不生成 CallId 或写 History | yes，`agent-runtime` |

## Uncertainties

- 无。TOCTOU 已作为 RR-006 的明确安全边界记录。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 通过 ToolExecutor 调度仓库工具 | `src/agent/mod.rs` — `Agent::run_turn` |
| CLI composition root | 根据 `--repo` 创建 RepositoryBinding 和 ToolRegistry | `src/main.rs` — `run`, `CliArguments::parse` |

## Archive Pointer

- 详细稳定安全契约见 `docs/BEHAVIOR_CONTRACT.md` 的 Repository safety rules。
