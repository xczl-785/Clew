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
- **last_verified**: 2026-09-02

## Capability Summary

RepositoryBinding 是允许访问根目录及路径规则的唯一事实来源。
ToolRegistry 提供 `list_files`、`search_text` 和 `read_file`，所有操作都复用绑定边界。
工具输出具有稳定错误分类、确定排序和硬上限。
运行时绑定的目标仓库始终只读。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `RepositoryBinding::new` | Session 绑定用户指定仓库根目录 | `src/repository/mod.rs:81` | 要求根存在且为目录，并保存规范化根 |
| `RepositoryBinding::resolve` | 工具解析相对目标路径 | `src/repository/mod.rs:96` | 解析符号链接后重新验证根内边界 |
| `ToolRegistry::execute` | Agent 执行模型提出的工具名称与参数 | `src/tools/mod.rs:261` | 只分发三个已注册只读工具 |

## Current Rules

### RR-001: One canonical repository boundary

RepositoryRoot 在绑定时必须存在且为目录，并被规范化；后续工具不能自行采用另一套根目录或路径判断。

**Evidence**: `src/repository/mod.rs:81`, `tests/repository_binding.rs:41`

### RR-002: Escape paths are rejected before reading

绝对路径和包含 `..` 的路径被拒绝；已有符号链接解析后必须仍位于规范化根内。根内链接允许，根外链接拒绝。

**Evidence**: `src/repository/mod.rs:96`, `tests/repository_binding.rs:88`, `tests/repository_binding.rs:103`

### RR-003: Sensitive and unsuitable files are bounded

版本控制元数据、环境文件和 key/pem 文件不得被工具读取；二进制和超过 1 MiB 的文件被拒绝或在批量工具中跳过。

**Evidence**: `src/tools/mod.rs:287`, `tests/read_file_tool.rs:50`, `tests/repository_tools.rs:107`

### RR-004: Tool outputs are deterministic and limited

列表按路径排序且单层返回，搜索按路径和行号排序，读取保留原始行号；列表数量、搜索匹配、读取行数和序列化输出均有硬上限。

**Evidence**: `src/tools/mod.rs:58`, `src/tools/mod.rs:131`, `src/tools/mod.rs:213`, `tests/repository_tools.rs:23`, `tests/read_file_tool.rs:23`

### RR-005: Tool errors remain model-visible data

未知工具、参数错误、路径拒绝、文件类型和大小问题被转换为稳定错误 envelope，由 Agent 作为失败 Output 记录，而不是触发未定义文件操作。

**Evidence**: `src/tools/mod.rs:261`, `tests/repository_tools.rs:135`, `tests/read_file_tool.rs:38`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| 路径解析 | 根规范化、相对路径和符号链接复验 | `tests/repository_binding.rs` |
| 工具契约 | 参数缺省、上限、排序、截断和错误分类 | `tests/repository_tools.rs`, `tests/read_file_tool.rs` |
| Agent 恢复路径 | 工具失败形成 Output 后仍能继续模型循环 | `tests/m1_2_tool_loop.rs:118` |
| 真实证据闭环 | fixture 搜索和读取结果能支持带行号回答 | `tests/m1_3_real_repository.rs:10` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Call/Output 因果关系 | ToolRegistry 只返回 ToolResult，不生成 CallId 或写 History | yes，`agent-runtime` |

## Uncertainties

- 当前安全保证不覆盖另一个进程在路径复验与打开之间恶意替换路径组件的 TOCTOU。
- Git、CodeGraph、LSP、AST 和编译数据库适配器尚未实现。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 通过 ToolExecutor 串行执行仓库工具 | `src/agent/mod.rs:398` |
| CLI composition root | 根据 `--repo` 创建 RepositoryBinding 和 ToolRegistry | `src/main.rs:40`, `src/main.rs:56` |

## Archive Pointer

- 详细稳定安全契约见 `docs/BEHAVIOR_CONTRACT.md` 的 Repository safety rules。
