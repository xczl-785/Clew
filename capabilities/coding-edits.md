# 受控文件编辑与 Turn 差异

## 入口与使用

应用组合入口和SessionFactory显式调用`ToolRegistry::with_file_editing`。纯库`ToolRegistry::new`默认仍为只读工具；库调用者须安装绑定根对应的宿主权限并显式启用编辑。启用工具不增加权限。

`apply_patch`需要 `patch` 字符串，可选绝对 `cwd` 选择另一个已存在的本机目录。未指定时以下示例仍应用于会话绑定根；如果原任务在 B，在读取、补丁及运行检查各调用明确选 B 即可，权限不足仍依原规则拒绝或走原审批。

```json
{"patch":"*** Begin Patch\n*** Add File: src/example.rs\n+pub fn example() {}\n*** End Patch"}
```

`get_turn_diff` 接受 `{}`，查询本轮确认的净差异。编辑详情支持简体中文、繁体中文和英文，使用同一结果语义。

## 行为规则

本文拥有显式文件编辑、实际变更结果和当前Turn累计差异的可观察语义。权限来源与会话继承见[权限契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，四个读取工具的边界见[仓库规则](bounded-repository-access.md#行为规则)，Call/Output及调度见[行为总入口](../docs/contracts/BEHAVIOR_CONTRACT.md)，当前实施与验收状态只看[STATUS](../docs/STATUS.md)。

### 入口与操作范围

- 文件编辑是宿主显式装配的能力。仅构造只读工具注册表不授予写入；显式启用编辑也不能越过其有效权限。模型、补丁文本、Skills和History都不能增加授权。
- `apply_patch`正文为JSON对象`{"patch":"…"}`，其中是完整`*** Begin Patch`至`*** End Patch`文本。应用审批装配后可附权限契约规定的申请元数据，由统一准入层解释和剥离，不由补丁引擎自行扩权；可选 JSON 字段 `cwd` 与[仓库工具](bounded-repository-access.md#行为规则)同义。所有 hunk 与 Move to 必须是同一调用目录下的相对路径；不支持补丁正文指定 cwd、远程环境或跨多个根。
- 本地开放Add File、Update File、Delete File及Update带Move to，包括同一Call中的多个文件及同文件多个片段。Delete只删除支持范围内的单个文本文件，不递归删除目录。Move的源和目标均须满足访问及写权限；目标可被覆盖，实际delta保留被覆盖内容。
- 不同对象的 Move 仍按写目标、再删除源执行，不是原子重命名。整批预检先核对源非目录与可删性，计算所有应用后文本；同文件或已识别的大小写别名只更新原路径，不删除源、不承诺完成名称改大小写，实际 delta 不记录 Move。提交时仍复验对象关系；外部锁/权限竞态或真实 I/O 故障可能留下已写目标和原源文件，并回报真实部分结果。
- 复用现成补丁的解析、上下文匹配及行尾处理。匹配包含其空白/字符容忍规则，不承诺唯一精确匹配或整文件版本锁；找不到所需上下文时返回冲突。模型须基于当前内容判断业务正确性，不能因补丁可应用就宣称任务正确。
- Add可创建缺失父目录，也可写入已有目标；不把Add解释为create-only。对已有目标必须落实读写权限及受支持的文本边界，不以Add绕过拒读、大小或编码限制。

### 受控写入

1. Call成功记录后才执行。应用前解析完整请求，检查全部源与目标的操作范围、调用根与有效写权限；显式 cwd 与具体授权路径一同复核，等待审批后路径改指或失效不能启动；准入失败且未开始执行时不修改文件。
2. 实际读写仍经受控访问层逐操作复验。`cwd` 只选择一个目录而不是授权；hunk 不接受绝对路径、`..`，不能通过路径别名或目标不存在跳过调用根检查。逻辑路径和真实目标均受同一权限约束。
3. 宿主写权限使用既有规则优先级。每个编辑Call开始时物化readonly目标存在性：缺失readonly路径保留009已确认的首次创建边界，同Call内创建后不突然改用另一份授权；下一Call重新物化。deny不因不存在失效，只读库默认不获得写授权。
4. 编辑访问明确拒绝写路径中的符号链接、junction/reparse对象及多硬链接文件。不把读取工具支持根内链接访问的行为扩大为允许写入链接，也不以拒绝这些对象宣称具备对抗性TOCTOU保护。
5. 文件内容限UTF-8文本，拒绝NUL、非法UTF-8及超过1 MiB的已有或待写入内容；保留引擎实际处理的原始文本和行尾，不经读取工具的按行展示重建整文件。普通文件写入的I/O失败可能已改变内容，不能承诺单文件或跨文件事务。
6. 创建父目录逐段检查权限。失败不自动回滚已经创建的目录或已完成文件；返回的文本delta也不等于全部文件系统副作用清单。

范围和权限预检不取代应用时的内容匹配及系统I/O结果。外部进程在复验与打开之间对抗性替换对象的防护不属于当前保证；独占调度也不是跨进程文件系统锁。

### 结果、部分失败与容量

- 补丁格式错误在审批前返回 `InvalidPatch`，携带有界的解析原因（包含引擎提供的行号与格式要求）；输入超限返回 `PatchTooLarge`，参数不匹配返回 `InvalidArguments`。这些本地校验失败不进入审批、不产生文件副作用，也不附加审批拒绝回执；合法请求仍须通过原有路径、权限与最终启动门禁。
- 整批 Preflight 先完成路径/权限/类型/可删性检查与所有内容匹配，后项预检失败时前项也不写入。Commit 再按引擎顺序应用；真实 I/O 故障或提交期间取消仍可能留下已完成前缀，不自动撤销，不宣称磁盘事务。工具失败不意味着没有副作用。
- 每个Call只有一个对应Output。编辑结果区分执行状态、写入尝试、实际变化路径/数量、单次差异、差异精度以及稳定错误信息；实际delta来自已发生的应用，不把模型请求当作成功结果。paths包含成功Move的源及目标，绑定根内路径按原方式相对显示，根外用绝对路径，显式调用另回报规范化 cwd；changed_count为引擎delta条目数，不等同路径数；write_attempted也覆盖删除尝试。
- 模型普通回执保留实际路径、应用状态、计数、写入尝试、精确性和错误；`net_change` 区分本次净文本变化、无变化和无法确认。部分失败仍是失败，回报已确认的前缀；无净变化不否认实际写入尝试。收据已被旧版历史裁剪而不能核对时，不以片段作完整报告。用户审阅仍读取原 Output。
- `exact=false`表示无法给出可靠完整的文本delta，可能已有部分写入；不能用空差异推导文件未变。失败、取消、目录变化和不精确结果都须结合当前文件核验。
- Patch输入最多1 MiB，单个文件最多1 MiB。引擎受控源文本读取累计超过8 MiB时预检失败，整批不开始写入，不借Add容忍旧内容读取失败的路径继续写入。
- 序列化Output最多32 KiB。结果超限时裁剪单次/累计差异及路径列表并标记`truncated=true`；裁剪不改变执行事实，`changed_count`不能被裁剪后的列表长度替代。`exact`表达来源精度，`truncated`表达本次展示是否完整，二者独立。

### 当前Turn累计净差异

- `get_turn_diff`严格接收空JSON对象，返回当前作用域的累计净差异、精度和裁剪标记。`apply_patch` 的宿主审阅结果也保存此次应用后的累计快照；普通模型回执不自动传单次或累计差分，需要时主动调用 `get_turn_diff`。
- 作用域包含Thread、Session和Turn；父子或其他Turn不混算。没有运行上下文的直接库调用使用其注册实例中的独立直接调用作用域，不冒充真实Agent Turn。
- 累计器只消费确认的patch delta，按本机实际文件路径区分不同目录的同名文件，比较本Turn首次观察的前像与最新文本；同一位置改后还原可抵消。它是观察投影，不是第二份文件、历史日志或权限来源。
- 当前作用域累计观察预算为16 MiB，含delta文本以及路径/元数据估算。超预算释放精确跟踪内容并标为不可用，不禁止后续合法编辑，也不变相增加Turn调用次数门禁。
- 不精确delta、应用未可靠收口或已观察前像的连续性断裂会使累计器失效。失效后不可把空或旧差异显示成完整精确结果；结果缺失时不能从请求推造delta。
- 连续性检查只依据传入delta。后续patch发现同一路径的旧内容与此前已观察内容不一致时，可以发现中间的外部变化；没有后续观察的变化或未跟踪路径不由此被审计。
- Shell、格式化器、测试生成物和外部编辑器的变化不自动进入累计器。Git总diff可能包含用户已有修改，不能替代本Turn的变化归属。累计净差异不提供全仓审计或业务验收结论；工作区撤销由下述独立持久快照引擎负责，不从工具差异回执拼接。

### 调度、取消与持久恢复

两个编辑相关工具沿现有 Worker/Exclusive 路径执行。互斥默认覆盖同一 Thread 的普通调用；显式共享容量仍沿旧配置域保护。不存在跨 Agent 文件事务或任意进程/外部编辑器的锁。阻塞I/O未结束时仍占用许可，取消等待不代表实际文件操作已停止。

写入前已观察到取消则不再开始该操作；已经完成的写入保留，后续操作在访问边界响应取消。应用中的结果未可靠确认时，累计器不能继续保持精确。旧工作持有自己的作用域，迟到结果不得污染新Turn或改写已提交Output。

Call/Output、持久化fail-stop和恢复未知语义沿[持久恢复契约](../docs/contracts/PERSISTENCE_CONTRACT.md)：缺少Output时保留未知，不重放可能产生副作用的旧补丁；已有Output保留真实事实。历史不是文件备份，也不恢复内存累计器；新Turn建立新作用域，旧Turn只展示已经保存的结果快照。

### 模型与界面

定位原因、生成补丁、选择检查、解释覆盖程度及决定继续或交付属于模型判断。命令工具提供执行证据，编辑成功或检查退出0不自动成为业务验收通过；检查后继续修改时，模型须重新判断先前证据的适用范围。

界面消费原Call/Output，显示编辑对象、单次及Turn差异、精度不足、裁剪和错误。空净差异与累计不可用必须区分；未知或未确认结果沿通用工具详情展示，不伪造成功。恢复展示来自持久结果，不重新执行补丁。代码正文不进入低敏感Trace或诊断日志。集中审阅与反馈的推进范围由STATUS管理；不提供“接受=已查看”。用户显式 Turn Rewind 使用独立持久快照，不从现有 Turn 差异推导可撤销保证。

## 持久 Turn Rewind

普通持久会话在轮开始前拍基线，成功、失败和取消返回后拍终态；TUI `/rewind`（空输入双击 Esc）与 Desktop 回复旁的撤销入口共用 `rewind::service`。运行中不还原，先完成或 Stop。恢复由用户预览后确认，不向模型开放自主回滚工具。

- **Git 双轨**：临时 `GIT_INDEX_FILE` 与本地数据目录中的私有对象库，原始文件字节写 blob、`update-index` 后 `write-tree`；尊重 Git ignore，但仍覆盖已跟踪的 ignored 文件。不用 `git reset`、stash、commit，不写真实 index/HEAD/分支。原有 dirty 内容是轮前基线；本轮 shell/格式化器的非忽略文件也覆盖。原始 blob 不运行 clean/EOL filters，CRLF 不因 `.gitattributes` 丢失。
- **普通目录**：在编辑工具实际写入/删除前持久记录该路径前像（包含新建不存在标记、Move 源/目标），轮末记录后像。shell 在任意目录的全盘副作用不纳入，预览明确显示此范围。非 Git 不依赖 Git 可执行程序。
- **持久与容量**：快照位于会话 JSONL 同级的私有 `.rewind` 数据目录，不污染项目。默认保留 100 个有净改动的快照，可由 Desktop 调整为任意正整数。纯问答/改后还原不占保留槽；每累计32个有净变化快照或显式修改保留量时回收无引用对象，不在每轮扫描全部对象桶，不截断聊天记录。恢复保护快照也占一个保留槽。
- **精准恢复**：只修改所选轮及以后有净变化的路径，不扫除不相关用户文件。预览列文件、标准 unified diff 净 hunk、外部冲突；文本差异按256 KiB分页读取，总预览上限1 MiB；单文件对比输入超过512 KiB显示大文件提示，不构造无限diff。文件清单与已纳入快照的恢复字节不截断，验证门禁得到相同明确裁剪说明；当前字节与最近已知后像不同，或相邻轮前后像不连续，均要求单独选择覆盖或取消。确认绑定预览内容版本，预览之后文件再变必须重新预览，不能沿旧授权盲盖。
- **后悔与失败**：首次文件写入前持久保存保护快照，列表可选择撤回。文件 I/O 失败不宣称整批成功，可能已完成的前缀保留，保护快照仍可恢复。恢复后下一轮宿主提示模型：历史工具输出可能已不代表当前文件，应重新读取。提示在该轮实际采样并成功返回后一次性消费并持久清空；未采样、失败或取消保留供下一轮，保护快照不受影响。进程中断未完成轮末快照时，冷读保留的 pending 前像形成代码恢复项；因缺少可信轮后边界，全部净变化明确列为需覆盖确认，不伪装正常无冲突恢复。
- **三模式**：仅代码保留对话；代码+对话恢复到所选轮开始前并创建独立分叉；仅对话分叉不动代码。首轮前分叉生成空历史。原始日志与费用事实不删。超过保留量或纯问答无代码快照的轮仍可仅分叉对话。

单文件超过20 MiB跳过且不读入内存；前后任一侧超限的路径不作为“删除”恢复，当前待覆盖文件超限且无法保护时拒绝自动覆盖。Git子进程单次5秒超时会结束子进程并返回可诊断错误；轮前快照超时沿既有告警降级，不阻断普通对话。损坏的pending.json保留为隔离文件并告警，不再阻塞列表或新轮。Windows目录链接按目录链接恢复；缺少系统软链权限时明确提示启用Developer Mode或人工恢复，不删除当前文件、不以普通文件冒充链接。

链接/二进制字节可保存，Git submodule 内部、ignored 构建缓存、外部网络动作不回滚。恢复不会递归替换目录，父路径被改成链接/非目录时要求先处理路径。不是跨进程文件系统事务，外部编辑器或后台命令在最终检查后继续写入仍可能竞争；检查与用户确认不等于锁住所有写者。开始快照不可用不会阻断普通编辑，但明确提示该轮不可撤销；已启用的非 Git 前像持久化若失败，该次文件写入不开始，验证门禁不能把缺快照当无变化。

实现：`src/rewind/`、`src/agent/tasks.rs`、`src/tools/editing.rs`；回归：`rewind::tests`、`thread_store::fork::tests::rewind_*`、`tests/rewind_stdio.rs`。Windows Git 参数与影子 index/objects 环境路径使用等价的常规路径拼写，不因 `\\?\` 前缀误拒仓库。Windows `rewind_stdio` 的命令场景从 `MXC_TEST_HELPER`（或 Cargo 产物旁既有 `mxc/0.1.0/mxc-helper.exe`）复制到测试私有应用布局，不更改生产 helper 查找策略。平台与实际执行结果见 STATUS，不以跨平台测试源码代替 Windows 实测。

## 实现责任与限制

| 入口 | 责任 |
| --- | --- |
| [tools/editing.rs](../src/tools/editing.rs) | 工具声明、完整请求准入、受控文件系统适配、结果及Turn作用域 |
| [repository/edit.rs](../src/repository/edit.rs) | 相对路径、权限、对象类型和有界文本I/O；拒绝reparse/硬链接写入 |
| [permissions.rs](../src/permissions.rs) | 公共规则与每Call的写权限物化快照 |
| [coding-patch](../crates/coding-patch/UPSTREAM.md) | 固定版本复用的解析、匹配、应用delta及累计算法；来源、许可证和适配范围 |
| [TUI差异详情](../src/tui/patch_details.rs) | 只读展示原工具结果，不生成执行事实 |

长命令续接与多 Agent 编码见[受限命令](restricted-commands.md)和[子 Agent](subagents.md)。整体审阅与其他候选见[延期事项](../docs/DEFERRED.md)。

## 回归定位与影响面

以下列出源码中的确定性证据入口，不表示每次阅读本文都重新运行测试；实际执行、安装与体验记录由STATUS及交付记录维护。

| 变更主题 | 相关检查 |
| --- | --- |
| 补丁格式错误与审批分类 | [editing_tests.rs](../src/tools/editing_tests.rs)：`malformed_patch_reports_parse_reason_before_approval_and_can_be_corrected`，覆盖 Ask/Auto/Full Access 的具体解析错误、无写入及纠正后继续执行；结果语义见[编辑规则](#结果部分失败与容量) |
| 工具注册、宿主显式启用及权限 | [coding_tools.rs](../tests/coding_tools.rs)：`defaults_remain_readonly_and_editing_requires_explicit_host_opt_in`、`readonly_target_rejects_all_files_before_any_write_and_cancelled_job_does_not_start` |
| 多文件、用户修改、操作预拒绝和部分失败 | 同文件：`multi_file_patch_preserves_user_changes_and_exposes_actual_diff`、`outside_source_or_move_target_rejects_the_whole_patch_before_writing`、`later_conflict_keeps_all_files_unchanged_and_reverted_changes_cancel_turn_diff` |
| 删除、移动、覆盖及别名保护 | 同文件：`delete_and_move_report_actual_changes_and_preserve_overwritten_target_in_diff`、`added_then_moved_then_deleted_file_leaves_no_turn_diff`、`delete_and_move_require_source_and_destination_permissions_before_any_write`、`move_with_delete_locked_source_fails_preflight_without_writing_target`、`failed_delete_preflight_preserves_every_file_and_never_removes_a_directory_tree`及两个`move_to_*`别名测试 |
| Turn作用域、持久事实和未知恢复 | 同文件：`actual_agent_outputs_and_durable_history_keep_diff_scoped_to_the_current_turn`、`interrupted_patch_call_is_unknown_and_never_replayed_on_recovery` |
| 子方真实上下文及共享文件冲突 | [应用编码测试](../src/subagent_tools/coding_tests.rs)验证子Thread/Session/Turn和followup空累计；[库层冲突测试](../tests/multi_agent_patch_conflicts.rs)验证旧上下文冲突/回读修正与非重叠补丁，不宣称任务级锁 |
| 真实I/O失败、外部变化及Call读取预算 | 同文件：`real_write_failure_preserves_previous_file_and_invalidates_cumulative_diff`、`intervening_external_content_invalidates_turn_diff_without_failing_the_next_patch`、`distinct_large_file_reads_fail_preflight_without_any_prefix_writes` |
| 路径、readonly、链接、硬链接及原文字节 | [repository/edit.rs](../src/repository/edit.rs)中的`tests`：只读默认、更具体write、缺失readonly每Call物化、硬链接、Windows junction、UTF-8/BOM/CRLF及文件上限 |
| 上游格式、匹配、delta和累计逻辑 | [组件测试](../crates/coding-patch/src/tests.rs)及其parser/seek_sequence等模块内测试：多文件前缀、失败精度、外部前像连续性和不同环境身份 |
| 差异摘要、精度不足和语言投影 | [patch_details.rs](../src/tui/patch_details.rs)中的`tests`及[activity.rs](../src/tui/activity.rs)的编辑活动检查 |

修改新工具结果字段时需同时核对模型输出、TUI实时/恢复投影和裁剪；修改访问层或权限时需核对原四个只读工具及命令权限保持原职责。修改复用组件时保留来源说明与上游行为回归，不把整个Codex运行时带入CBA。

代码加对话分叉的保护快照属于原会话；需撤回该代码恢复时，回到原会话打开 Rewind 选择保护快照，新分叉不会复制原会话快照库。
