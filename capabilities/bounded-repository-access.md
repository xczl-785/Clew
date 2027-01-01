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

[路径与权限](#repository-safety-rules)覆盖四个工具。参数与分页见[工具说明](#repository-tools)，执行失败和 Call/Output 因果见[共享契约](../docs/contracts/BEHAVIOR_CONTRACT.md)。

## 行为规则

### Repository safety rules

绑定根划定路径范围，宿主有效权限决定是否可读。两项检查同时适用。

### RR-001: One canonical repository boundary

- 创建 Repository Binding 时，RepositoryRoot 必须已存在且是目录；创建过程将其规范化为稳定的绝对根路径，否则 Session 不能开始仓库访问。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryBinding::new`
- test: `tests/repository_binding.rs` — `binding_requires_an_existing_directory_and_canonicalizes_it`

### RR-002: Escape paths are rejected before reading

- `cwd` 是唯一选择调用根的绝对目录字段；`path` 只接受相对路径。绝对 `path` 和包含父目录分量 `..` 的路径在目标访问前直接拒绝。
- 输入路径相对于当次规范化目录解析；已有符号链接的实际目标仍须位于该目录内。不同调用不会共享上次的 `cwd`。
- 最终目标仍在调用范围内的符号链接允许显式读取；链接指向范围外则返回 `PathEscapesRepository`，不读取目标内容。
- 通过词法边界检查但目标不存在时返回稳定的 `NotFound`。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`, `normalize_relative_path`
- tests: `tests/repository_binding.rs` — `rejects_absolute_paths_and_parent_traversal_before_resolution`, `allows_internal_symlinks_and_rejects_external_symlinks`

### RR-003: Effective permissions and file limits govern reads

- RepositoryAccess 在实际读取与枚举前，对逻辑绝对路径及符号链接解析后的真实目标执行同一有效权限的 read 判定；普通别名不得绕过目标的 deny，命中时返回稳定的 `AccessDenied`。RepositoryBinding 只拥有仓库身份与根内路径边界，不拥有会话授权。
- 文件名本身不再构成独立拒读名单；没有 deny 时，`.git/`、`.svn/`、`.hg/`、`.env`、`.env.*`、`*.pem`、`*.key` 可被读取、列举和搜索。默认元数据只读是写保护，不是拒读。
- deny 同时约束直接读取、列举、查找与搜索。枚举在返回条目、递归和分页之前过滤拒绝目标，保留聚合跳过计数；这不构成完全隐藏路径存在性的承诺，也不宣称命令沙箱的父目录枚举与工具输出完全相同。
- 有效权限由会话工具上下文提供，与命令可用性分离；非 Windows 和禁用命令不跳过权限检查。纯库 `ToolRegistry::new` 使用明确的只读默认快照；调用方可通过 `with_permissions` 注入同仓库权限。应用新建/恢复重新计算，子 Agent 继承父方快照，History 中的绑定身份不携带授权。
- 被拒绝的读取要返回可理解的错误类型，不泄露目标内容。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`; `src/permissions.rs` — `EffectivePermissions::can_read`; `src/tools/mod.rs` — `ToolRegistry::read_file`, `ToolRegistry::search_text`, `ToolRegistry::list_files`
- tests: `tests/repository_tools.rs` — `read_permissions_apply_without_commands_and_filter_before_pagination`, `bulk_tools_skip_denied_files_and_bound_search_matches`, `tools_reject_aliases_to_denied_targets_after_canonicalization`

### RR-004: Tool outputs are deterministic and limited

#### Repository tools

应用中的四个工具都接受可选 `cwd`：一个可读取、已存在的本机绝对目录。省略或显式 `null` 时使用当前会话绑定根；显式无效、缺失、非目录或拒读时失败，不回落。调用内 `path` 和结果条目相对该目录，显式调用的结果另含规范化 `cwd`（元数据超出输出限额时可省略并标记截断）；分页须重复相同的 cwd、路径及过滤条件。只选本次工具目标，不切换项目、会话、指令来源、配置或权限，不从上次命令继承 cwd。独立只读库默认和审批审查器仍不能选择绑定根外的目录。

##### `list_files`

列出某个相对目录下的有限文件集合，不递归。`path` 缺省为 `.`；`limit` 缺省为 200，允许模型指定 `1..=500`，超出范围返回 `InvalidArguments` 而不是静默修正。结果包含目录、实际返回数、limit、`truncated` 和按路径稳定排序的条目，并同时受 32 KiB 总输出上限约束。`offset` 是权限过滤后的零起始偏移，缺省为 0；截断时通过 `next_offset` 继续读取，未截断时为 null。下一偏移按实际返回数计算，包含因字节上限裁剪的情况。偏移超过结果范围返回空页。

##### `find_files`

在 `path` 指定的相对目录内递归查找普通文件，不读取内容。`path` 缺省为 `.`；`query` 缺省为空，按仓库相对路径（使用 `/` 分隔）执行区分大小写的字面子串匹配，不是 glob 或正则；`extensions` 缺省为空，非空时再按扩展名过滤，规则与 `search_text` 一致。空条件用于列举指定范围内的文件。

按每层目录路径排序、深度优先遍历，结果不是全局路径排序。遍历中遇到的符号链接、特殊条目、不可读/被占用/竞态消失的单个条目或子目录跳过并计数，拒绝目录不进入；显式起始目录由 RepositoryAccess 解析、复验并检查权限。`skipped_entries` 只计本次已访问范围内的跳过项，不代表全仓库总数。工具不应用 `.gitignore` 或默认构建目录过滤。

`limit` 缺省为 200、范围为 `1..=500`；`offset` 缺省为 0，表示符合过滤条件的文件偏移。返回文件路径、实际数量、`truncated` 和 `next_offset`，最终 JSON 最多 32 KiB；路径按整项裁剪。达到一页数量后再发现一个匹配即可停止遍历，不为获取总数扫描余下仓库。该边界不限制无匹配扫描或单目录枚举的工作量。

两个发现工具的分页均无服务端快照：继续时保持相同目录及过滤条件，仓库不变时保证按顺序续读；仓库变化可能导致遗漏或重复，应从头查询。分页会重新枚举，深偏移不保证常数时间。截断后模型可缩小查询范围，也可用 `next_offset` 继续。

##### `search_text`

`path`指定相对目录，缺省为`.`；不支持单文件路径，传入文件返回`NotADirectory`。检查单文件使用`read_file`，目录搜索可通过`extensions`缩小范围。

在可选相对范围和扩展名过滤内递归执行区分大小写的字面文本搜索，返回按路径和行号稳定排序的相对路径、行号和短文本。最多返回 50 个匹配，每行文本最多 300 个字符，包含查询和范围等元数据在内的最终序列化输出最多 32 KiB；匹配或元数据因上限被裁剪时返回成功并标记 `truncated`。扩展名在 Windows 上忽略 ASCII 大小写，其他平台区分大小写。搜索不跟随目录符号链接；二进制、超过 1 MiB、被拒绝、不可读、被占用或竞态消失的文件/子目录被跳过并计数；起始根目录无效仍返回错误。

##### `read_file`

读取一个相对文件路径的 1-based 闭区间，保留原始行号。`start_line` 和 `end_line` 必须显式提供且顺序合法；单次最多返回 2000 行和 32 KiB，受上限截断时返回成功并标记 `truncated`。0 字节空文件从第 1 行读取返回空成功（`lines=[]`、`end_line=0`）；其他起始行超过文件末尾返回 `LineRangeOutOfBounds`；二进制、超过 1 MiB 或被拒绝文件分别返回稳定失败。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolRegistry::list_files`, `ToolRegistry::search_text`, `ToolRegistry::read_file`, `serialize_bounded`
- tests: `tests/repository_tools.rs` — `searches_literal_text_recursively_with_stable_evidence`, `search_output_limit_includes_ascii_utf8_and_json_escaped_queries`, `lists_only_one_directory_level_in_stable_order`, `list_limit_is_agent_controlled_but_strictly_bounded`; `tests/read_file_tool.rs` — `reads_an_explicit_inclusive_line_range_with_original_line_numbers`, `escaped_json_content_still_obeys_the_total_output_limit`

### RR-005: Tool errors remain model-visible data

四个工具使用统一的稳定错误分类：`InvalidArguments`、`NotFound`、`NotAFile`、`NotADirectory`、`PathEscapesRepository`、`AccessDenied`、`BinaryFile`、`FileTooLarge`、`LineRangeOutOfBounds`、`Io` 和 `UnknownTool`。不可缩减的序列化结果超限返回 `OutputTooLarge`，不触发 panic；`InvalidArguments` 保留有界 serde 字段/类型/位置原因。工具失败是可恢复 Output，不直接终止 Turn。

**Evidence**:
- implementation: `src/tools/mod.rs` — `ToolExecutor for ToolRegistry::prepare`, `failure`, `repository_failure`
- tests: `tests/repository_tools.rs` — `registry_rejects_unknown_tools_without_repository_access`; `tests/read_file_tool.rs` — `rejects_invalid_arguments_and_a_range_starting_after_eof`

### RR-006: The path boundary does not claim adversarial TOCTOU protection

当前的路径安全保证假定另一个进程不会在“最终路径复验”和“实际打开”之间对抗性地替换路径组件。普通的仓库内容变化仍需正常处理，但针对恶意并发符号链接替换的 TOCTOU 防护不在保证范围内；若未来把目标仓库视为能主动配合攻击的主体，文件访问必须升级为基于受控目录句柄或 capability 的实现后，才能扩大该安全声明。

**Evidence**:
- implementation: `src/repository/mod.rs` — `RepositoryAccess::resolve`, `RepositoryAccess::read_text`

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
