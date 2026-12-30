# P4 硬链接拒绝失败调查

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

2026-10-28。此次仅只读核对已有测试、模块转换和固定 MXC 源码；未修改实现/断言，未执行新的探针或测试。

## 结论

**没有找到本地转换丢失 `denied_paths` 的证据。已确认启动前对象归一化只比较显式策略条目，并不发现获准目录内部的全部硬链接。** 本次测试中的 `allowed` 目录与 `outside/existing.txt` 文件不是同一个对象，`allowed/alias.txt` 没有作为独立策略条目出现，因此该归一化不会给 alias 补上拒绝。

主方实测报告显示：未获授权的原路径写入被拒绝；在获准目录里的硬链接名字读取同一对象却成功。这证明**当前固定模块/依赖/宿主组合不满足该场景的“被拒绝文件对象通过任意名字均不可访问”要求**。结果与按访问路径施加限制相符，但仅凭这次结果和用户态源码，不能断言全部 PSEC 内核策略都是纯路径语义，也不能判断它是宿主实现缺陷还是正式 API 预期。

2026-10-28 用户确认移除普遍对象拒绝要求，沿用 Codex/MXC 显式策略条目的别名冲突收紧规则。原任务书没有该普遍要求；零阶段仅提出调查硬链接。首次增加强制预期的是提交 82f5aed 的测试注释及断言。报告随后将其升级为门禁，这是 Agent 的判断错误，现撤回。历史测试失败不是已证明的迁移回归，也不能说明完整 Codex 必然具有相同运行结果。
## 已有运行事实与证据边界

事实来自主方本轮执行结果，本文没有重跑：

1. `tests/execution.rs::native_outside_grant_and_denied_hardlink` 第一段：`allowed` 是唯一新增 RW 目录；写 `outside/existing.txt` 返回拒绝，原内容 `original` 保留。
2. 第二段：宿主预先通过 `std::fs::hard_link` 在 `allowed/alias.txt` 建立同一文件的名字；策略新增 deny `outside/existing.txt`，不显式列 alias。
3. 通过 alias 读取实际得到业务 exit 0 和 `read:original`，期望的 exit 18/PermissionDenied 断言失败。外层资源清理已确认。

这次没有验证 alias 写入、执行期间新建/替换硬链接、junction、UNC 或其他 OS 版本。不得把读绕过直接写成“写绕过已实测”，也不得把 clean 资源回收误认为访问控制成功。

## 源码链

本地路径相对 RestrictedExecutionMxc；依赖路径相对固定 MXC `6cd3d58f05d3447e67109cfb75e042803b843ca4`。其缓存 HEAD 已核对；`git status --short` 仅有 Cargo 生成的 `.cargo-ok`，未发现所查源码修改。

| 层 | 位置 | 观察 |
| --- | --- | --- |
| 测试输入 | `tests/execution.rs:252–294` | RW 为 `allowed` 目录；deny 为外部原文件；alias 只出现在业务 argv，未作为策略条目 |
| 中立请求转换 | `src/request.rs:166–169` | RW/RO/deny 三个 Vec 各自 clone 到 ContainerPolicy；没有按 cwd 或授权根过滤掉 deny |
| 对象归一化调用 | `src/request.rs:204–210` | 调用固定 `normalize_object_conflicts`；仅当它返回新策略时替换；不吞归一化错误继续启动 |
| helper | `src/bin/mxc-helper.rs:59` 起 | 使用 `to_native()` 的结果，检查 deny capability 后直接传原生 runner；没有重建/删除 deny |
| 归一化输入域 | MXC `src/core/wxc_common/src/filesystem_object.rs:302–327` | 仅遍历 readwrite_paths、readonly_paths、denied_paths，把这些条目的对象 ID 分组；无目录递归遍历或硬链接名字枚举 |
| Windows 对象身份 | 同文件 `:136–181` | 对单个条目使用 CreateFileW / FileIdInfo 获取身份；不是对目录所有后代建立身份集合 |
| 归一化输出 | 同文件 `:351–395`、`:397` 起 | 仅对同对象且不同 intent 的已列条目取最严格模式；没有收紧时返回 None；原本 denied 条目不会因没有别名冲突被删除 |
| 上游 hardlink 单测 | 同文件 `:567–590` | 显式把文件名 a 放 RW、硬链接名 b 放 RO，验证二者均收紧到 RO。该测试没有覆盖“RW 父目录，未列出的后代 alias” |
| PSEC 序列化 | MXC `src/backends/appcontainer/common/src/base_container_helpers.rs:45–66` | `spec.fs_deny = non_empty_paths(&request.policy.denied_paths)`；`:113–115` 仅判断空列表并 clone，未扫描/扩展 alias |
| Wire schema | MXC `external/windows-sdk/ProcessSecurityEnvironment.fbs:46–48` | fs_read_write / fs_read_only / fs_deny 均为字符串数组；此数据形式本身不足以证明内核按字符串还是对象执行 |
| runner传递 | MXC `.../base_container_runner.rs:1129`、`:1182–1183`、`:1527`起、`:1595–1618` | clone 请求、构建 PSEC blob、创建安全环境、附加到进程启动；读取到的此链中没有丢弃 deny 的转换 |

固定 Codex 的 `codex-rs/mxc-sandbox/src/policy.rs:328–335` 也调用这一对象归一化函数。其卷根展开和权限解析并非遍历每个获准目录的全部硬链接；不能假设完整搬回 Codex 权限类型就会修复本例。

### 为什么归一化没有发现此次 alias

```text
策略条目                      取得的对象身份
RW allowed/                   directory A
RO fixture-binary-directory/  directory B
RO Windows/                   directory C
DENY outside/existing.txt     file X

业务要读 allowed/alias.txt    file X，但不在上面的条目集合中
```

四个条目没有组成“同对象且不同权限”的组。归一化没有关于 `allowed/alias.txt` 的输入，自然也没有对应的输出拒绝项。它的名称容易让人误认为提供完整对象级隔离；源码只证明启动时有限条目集合上的对象冲突收紧。

上游 `filesystem_object.rs:16–21` 的注释讨论 Linux/WSLC 路径隔离局限。这可以帮助理解算法动机，**不能直接引用为 Windows PSEC 的正式行为承诺**。本报告对 Windows 的判断以本次实测和上述确切转换链为限。

## 已确认决定与本轮验证

移除普遍对象拒绝门槛，不更换后端、不增加递归扫描或对象隔离设计。上文保留历史观察及当时失败的预期；不再将该预期视为有效要求。

原测试改名为 `native_outside_grant_and_explicit_alias_conflict`，保留越界写入拒绝检查；硬链接部分把 alias 明确列入 RW、原文件明确列入 deny，检查同一对象的显式冲突收紧后读取被拒绝。经授权宿主环境运行该测试通过，未修改生产实现。它不要求发现未列出的别名。

固定 Codex 的 `codex-rs/mxc-sandbox/src/policy_tests.rs:322` 还验证卷根展开引入的硬链接别名不会将只读对象变成可写；本模块当前不支持卷根授权，不据此宣称完整权限语言已迁移。后续缺口见 STATUS。