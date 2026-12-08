# 自定义项目根标记与规则文件候选：Codex 调查及 CBA 候选方案

本文回答自定义项目根标记和 fallback 规则文件名分别解决什么问题、Codex 如何实现，以及 CBA 若选择该增强应如何保持现有边界。Codex 部分是固定版本的静态源码结论；CBA部分保存本次调查形成的方案；用户已于2026-11-09明确选择实施，执行与验证见[交付记录](../2026-11-09-rule-discovery-and-file-search.md)。本报告不替代现行契约或当前状态。

调查日期：2026-11-09。参考仓库：`D:\Program\codex`，HEAD 为 `013972416711fafcc05fee618d42d22d1a4e3c7c`。未运行参考仓库测试，未修改其文件。当前 CBA 行为以[项目规则契约](../../contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)为准；是否选择实施及当前动作以 [STATUS](../../STATUS.md) 为准，延期条件由 [DEFERRED](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#项目规则对齐后续本轮不自动启动)维护。

## 两个配置的目的

项目根标记决定向上发现规则时在哪里停止；fallback 文件名决定每个目录在没有标准规则文件时还尝试哪些名称。二者独立，fallback 文件存在不会自动成为项目根标记。

这类增强适用于已有非 Git 项目边界，或团队已有异名规则文件、希望迁移而不重复维护正文的场景。普通 Git 项目继续使用 AGENTS.md 时，没有必须增加这些配置的要求。规则发现根也不是工作区读写权限根，发现祖先规则不能扩大工具权限。

## Codex 的实际行为

### 配置、默认值及来源

示例为 Codex TOML 配置，不是已经支持的 CBA 配置：

```toml
project_root_markers = [".git", ".project-root"]
project_doc_fallback_filenames = ["TEAM_GUIDE.md", ".instructions.md"]
```

| 配置 | 缺省 | 显式配置含义 |
| --- | --- | --- |
| `project_root_markers` | `[".git"]` | 替换整个默认列表，不自动追加 `.git`；`[]` 关闭父目录遍历 |
| `project_doc_fallback_filenames` | `[]` | 标准文件之后的有序候选，不是额外合并文件 |
| `project_doc_max_bytes` | 32 KiB | 项目规则正文共享读取预算，当前跨所选执行环境共享 |

marker 解析器要求字符串数组，缺省与显式空数组不同。fallback 在构造 Config 时 trim 各项并移除空白项，后续生成候选时按字符串相等去重、保持第一次出现的顺序。

规则发现重新合并非 Project 配置层以取得 marker；项目自己的 `.codex/config.toml` 不能修改用于寻找自己的规则发现根。fallback 则来自解析完成的 Config，没有在该处像 marker 一样再次排除 Project 层。配置系统支持包、系统、用户、选定 profile、运行时及受管理配置等来源；项目发现前明确合入 managed 配置，其注释说明 managed 在该阶段优先于 CLI，不能简单概括成 CLI 永远最高。

证据（相对参考仓库根；行号对应上述固定版本）：

- `codex-rs/config/src/project_root_markers.rs:5`：默认标记、类型检查及显式空数组。
- `codex-rs/config/src/config_toml.rs:75`、`:335`、`:524`：预算默认及配置字段。
- `codex-rs/core/src/config/mod.rs:4502`：预算与 fallback 归一化。
- `codex-rs/core/src/agents_md.rs:200`：发现时排除 Project 配置层。
- `codex-rs/config/src/loader/mod.rs:349`：项目发现前合并 managed 配置。
- `codex-rs/core/src/agents_md_tests.rs:1448`：项目配置不能覆盖 marker 的测试。

### 根选择与目录顺序

从 cwd 本身向文件系统根逐层寻找。每层尝试配置的 marker，最近一个存在任意 marker 的目录成为根。目录距离优先于 marker 列表位置，不是在整条祖先链上优先寻找列表第一项。

该 AGENTS 发现路径只要求 marker metadata 存在，不要求普通文件、目录或有效 Git 仓库。找到根后，从根到 cwd、包含两端，每层选择规则文件；找不到任何标记或配置 `[]` 时，只检查 cwd。不会递归扫描 cwd 下的目录。

例如 cwd 为 `/work/a/b`，`/work/.project-root` 和 `/work/a/.git` 均存在，配置 `[".project-root", ".git"]` 时根是更近的 `/work/a`。如果配置只有 `[".project-root"]`，则 `.git` 不再参与发现，根变为 `/work`。

注意 Codex 配置加载器另有项目根／信任发现函数，对 `.git` 带额外检查；不能把它的所有细节混入 AGENTS 根发现结论。

证据：`codex-rs/core/src/agents_md.rs:215`、`:223`，`codex-rs/file-system/src/find_up.rs:87`、`:110`；对照另一路 `codex-rs/config/src/loader/mod.rs:1528`。

### 同目录规则文件选择

每目录固定顺序：

```text
AGENTS.override.md
AGENTS.md
project_doc_fallback_filenames 中的第一个名称
project_doc_fallback_filenames 中的后续名称
```

仅取首个 metadata 表示为文件的候选，同目录不合并多份文件。目录等非文件条目不命中；允许链接，由文件系统 metadata 语义决定其目标。空或仅空白文件同样占据候选位置：例如空 AGENTS.override.md 遮蔽同目录 AGENTS.md 和 fallback，读取阶段不产生正文，但不会重新选其他候选。它不清除祖先或宿主规则。

例如配置 `['TEAM_GUIDE.md', 'WORKFLOW.md']`：

| 当前目录中的文件 | 选中项 |
| --- | --- |
| AGENTS.md、TEAM_GUIDE.md | AGENTS.md |
| 空 AGENTS.override.md、AGENTS.md | 空 override；该目录不追加正文 |
| TEAM_GUIDE.md、WORKFLOW.md | TEAM_GUIDE.md |
| 仅 WORKFLOW.md | WORKFLOW.md |

证据：`codex-rs/core/src/agents_md.rs:242`、`:254`、`:168`；测试 `codex-rs/core/src/agents_md_tests.rs:1644`、`:1665`。

### 名称校验、信任、容量及错误

fallback 必须是目标执行环境的文件名。候选阶段排除空串、`.`、`..`、`/`、NUL；Windows 执行环境还排除反斜杠和冒号。因此父路径、绝对路径、UNC、盘符、设备路径、ADS 等不能作为 Windows fallback 探测。按执行环境的路径约定而非宿主约定判断，POSIX 允许文件名中的反斜杠和冒号。无效项警告后忽略，重复项不重复探测。marker parser 本身只有字符串数组检查，没有相同的简单名称过滤；这是实际差异，不建议 CBA 为对齐而复制宽松部分。

active project 明确为 untrusted 时，跳过项目 AGENTS 加载，保留宿主 user instructions。当前全局及线程说明由宿主传入，不能把项目 fallback 推导成全局文件发现设置。

项目正文按根到 cwd 消耗共享预算。超限截取字节前缀、记录警告，然后 UTF-8 lossy 解码；空白正文不加入且不扣该正文预算。marker metadata 错误在此路径按缺失忽略；候选 metadata 除 NotFound 外错误返回失败。已选文件读取时 NotFound 跳过，但不重新挑同目录 fallback；其他错误返回失败。最外层无 sandbox 时记录错误并继续，有 sandbox 时向上传播。因此“Codex 遇到读取错误始终中止”并不成立。

证据：

- `codex-rs/core/src/agents_md.rs:272`：候选名称校验及去重。
- `codex-rs/core/src/agents_md_tests.rs:1577`：Windows/POSIX 路径候选在探测前过滤。
- `codex-rs/core/src/agents_md.rs:63`：untrusted 项目跳过。
- `codex-rs/core/src/agents_md.rs:68`、`:145`：共享预算、截断、解码及读取错误。
- `codex-rs/core/src/agents_md.rs:97`：最外层按 sandbox 分支处理错误。
- `codex-rs/file-system/src/find_up.rs:110`：marker metadata 错误策略。

## CBA 最小完整方案（用户已选择）

### 配置和选择行为

建议在现有用户级应用配置中增加独立 `project_instructions` 分组；字段方案如下；当前实现与验证状态由STATUS及交付记录维护：

```json
{
  "project_instructions": {
    "root_markers": [".git", ".project-root"],
    "fallback_filenames": ["TEAM_GUIDE.md", ".instructions.md"]
  }
}
```

1. 缺省 `root_markers=[".git"]`、`fallback_filenames=[]`，保持现有使用不变。显式列表替换默认值；`root_markers=[]` 只检查绑定工作区根。
2. 两项均来自应用配置，不新增仓库配置层、trust 系统或专门管理界面。不得从仓库规则正文中取得发现策略。
3. marker 和 fallback 均要求简单非空名称，拒绝绝对路径、路径分隔符、`.`、`..`、NUL，Windows 额外拒绝冒号；保持顺序去重。非法配置沿项目已有配置错误路径暴露，不静默转回默认。
4. 从绑定工作区根向上寻找最近存在任一 marker 的目录，再从发现根到绑定工作区根处理各层。命令的 cwd/cd 不改变规则发现范围。
5. 项目同目录选择 `AGENTS.override.md → AGENTS.md → fallback` 的首个普通文件；选中后为空也不回退。fallback 只补项目规则候选，不改变全局来源。
6. 全局仍沿用现有 AGENTS.override.md／AGENTS.md 顺序，**空全局 override 可回退默认文件**；这与项目空 override 的遮蔽语义明确区分。

### 保留 CBA 现有边界

根发现、候选探测和读取继续使用现有有效读取权限，检查逻辑路径及规范化目标。发现祖先规则不扩大 Repository Binding 或工具读写根；新 marker 不成为命令权限来源。

保留严格 UTF-8、NUL 拒绝、项目共享 32 KiB、全局独立 32 KiB、截断标记和来源提示。已选文件读取失败中止装配，不照搬 Codex 的 lossy 解码、丢失文件跳过、无 sandbox 记录后继续等容错分支。不增加规则正文持久化、额外预算配置或字段级 World State 更新。

配置在 Session 装配时捕获，新建、恢复、重新打开及模型重建后生效。已有 Session 不热更新。子 Agent 项目加载使用所选发现策略，父方全局文本快照继承保持不变。实施时需要明确将策略随现有 SessionFactory 配置传递，而非临时读取全局可变值。

模型修改有效工作目录以下文件前，仍负责按路径查阅适用规则；相关模型指引应包含实际配置的候选名称，避免加载器支持 TEAM_GUIDE.md，而提示仍只要求检查两种标准文件。不能因此新增全仓扫描、按工具访问自动注入或后台监听。

### 正常、失败及边界场景

| 场景 | 候选方案的预期结果 |
| --- | --- |
| 不写新配置 | 与当前 `.git` 和两种标准候选行为一致 |
| 非 Git 项目有 `.project-root` | 显式配置该标记后加载标记根到工作区根的规则 |
| 只配置 `.project-root`，更近位置有 `.git` | 忽略 `.git`，不把显式列表当追加 |
| marker 列表为空 | 不读取工作区祖先规则，仍读取工作区根候选 |
| AGENTS.md 与 fallback 同时存在 | 只选 AGENTS.md |
| 项目 override 为空 | 遮蔽同目录默认及 fallback，不删除祖先规则 |
| 全局 override 为空 | 保持现行全局默认文件回退行为 |
| fallback 是 `../TEAM_GUIDE.md` 或 Windows UNC | 配置校验失败，文件系统探测前拒绝 |
| marker 或候选目标读取权限被拒绝 | 沿现有权限／装配失败路径处理，不扩大权限或静默沿用旧规则 |
| 已选文件在打开时消失、读取失败或含无效文本 | 装配失败，不把失败当作空白再选 fallback |
| 项目共享预算耗尽 | 保留现有截断及未完整来源提示，不冒充全部加载 |
| Session 运行时修改配置或磁盘规则 | 当前 Session 保持快照，重建后按当前配置和权限重读 |

### 实施和验收范围

最小代码范围是应用配置解析／例子、项目规则发现策略和 SessionFactory 传递，以及更深目录规则查阅提示。行为确定后更新项目规则契约、能力入口及延期状态；不新建通用规则 provider 抽象。

确定性验证至少覆盖默认兼容、替换而非追加、空 marker、最近根、根到工作区顺序、多个 fallback 顺序与去重、普通文件与空文件候选、非法名称在探测前拒绝、权限和真实路径检查。沿用已有预算／截断、严格文本、读取失败、Session 快照、子方继承及恢复测试，补受新策略影响的用例；纯规则发现不需要真实模型调用来证明。真实模型是否遵守更深目录规则属于另一个体验边界。

本次固定Codex调查没有运行参考测试。用户随后已明确选择该方案，CBA实施及验证由交付记录承接；本报告保留比较依据，不将参考源码断言当作本地测试通过。
