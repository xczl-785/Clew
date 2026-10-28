# P4 硬链接拒绝失败调查

2026-10-28。此次仅只读核对已有测试、模块转换和固定 MXC 源码；未修改实现/断言，未执行新的探针或测试。

## 结论

**没有找到本地转换丢失 `denied_paths` 的证据。已确认启动前对象归一化只比较显式策略条目，并不发现获准目录内部的全部硬链接。** 本次测试中的 `allowed` 目录与 `outside/existing.txt` 文件不是同一个对象，`allowed/alias.txt` 没有作为独立策略条目出现，因此该归一化不会给 alias 补上拒绝。

主方实测报告显示：未获授权的原路径写入被拒绝；在获准目录里的硬链接名字读取同一对象却成功。这证明**当前固定模块/依赖/宿主组合不满足该场景的“被拒绝文件对象通过任意名字均不可访问”要求**。结果与按访问路径施加限制相符，但仅凭这次结果和用户态源码，不能断言全部 PSEC 内核策略都是纯路径语义，也不能判断它是宿主实现缺陷还是正式 API 预期。

此时不能把断言改成“读取成功即通过”，也不能用“上游如此”宣布文件隔离已验收。该测试中的“object deny”是比源码已经证明的“列出的路径＋显式条目别名归一化”更强的语义。零阶段验证矩阵列入硬链接/越界行为检查，但原任务书未明确要求所有别名都按对象身份拒绝；因此这不是已经证明的迁移回归，而是需要明确的验收语义差异。不能由实现者静默增加更强承诺，也不能隐瞒实测限制。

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

## 决策与下一步边界

建议保留当前严格拒绝预期、失败测试和输出，暂停扩大真实文件隔离验收，先核对可执行修复或替代方案，向用户说明已发现的能力限制。不要把接受路径语义收窄当成默认下一步。方向必须明确区分：

| 方向 | 意味着什么 | 尚须证据 |
| --- | --- | --- |
| 保持“禁止对象经任何别名访问”的要求 | 当前组合不能验收；需要能落实该要求的后端/隔离存储设计或上游修复 | 受控对象级验证，包括已有及执行期间新增别名；不是再跑普通原路径拒绝 |
| 明确接受路径级限制及启动时显式条目冲突收紧 | 这是安全语义收窄，须用户明确接受；不能继续称通用对象级保护 | 文档、调用者限制与暴露接口一致；保留本失败为已知限制证据，不把它悄悄改成成功测试 |
| 拒绝已知高风险输入作为有限缓解 | 可以研究，但不能承诺已解决未知/后来创建的别名 | 拒绝规则覆盖面、执行中竞态、获准树内对象来源和新链接创建行为都需另行证明 |

不建议立即通过递归扫描获准目录并把扫描到的 alias 加入 deny 来“修复”验收：扫描可能漏掉其他名字，且与执行期间的目录/链接变化存在时间差。把当前已知 alias 显式加入 deny 可以作为将来的诊断对照，但不解决一般对象级约束，本轮也没有执行该探针。

后续诊断可优先保存实际 native 三列表及 PSEC blob 的脱敏形状/哈希，并增加“alias 也显式列为策略条目”的对照，以区分归一化能力与内核对任意别名的行为；不得输出 SDK 全量日志中的命令或环境秘密。本轮按主方指令不启动新探针；后续验证必须回答明确假设，不能反复探针到得到想要的通过结果。
