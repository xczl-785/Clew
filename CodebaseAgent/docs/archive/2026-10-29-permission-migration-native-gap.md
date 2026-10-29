# 权限迁移与缺失路径原生兑现调查

日期：2026-10-29。此记录区分实现、原生行为、曾考虑的候选及最终决定。当前动作归 STATUS。

## 最终行为决定

用户要求直接用当前 Codex 环境测试。通过默认沙箱 `exec_command`，在绑定工作区根 `D:/Program/AgentLab` 确认 `.agents/.codex/.aws` 原本不存在后，逐一创建目录、写入唯一测试文件并读回，全部成功；随后删除测试文件和空目录，最终均不存在。未申请提权，未修改既有 `.git`。该证据证明当前 Codex 会话也有此行为；未据此断言当前执行服务的具体后端版本或所有平台行为。

用户随后明确“照抄它的行为”。因此接受缺失 readonly 首次创建及写入，保留已有对象只读和显式 deny 的限制；不实现 readonly→deny 候选转换，不创建占位目录。原生回归调整为验证这个明确接受的行为，移除候选探针。此前失败是原先更强预期与实际机制不符，不再作为本轮阻塞项；并非宣称首次创建已被禁止。

最终 `permission_boundaries --include-ignored` 6 项通过，包含 21 个存在性场景及别名原生对照；`run_command --include-ignored` 7 项通过，覆盖路径、编码、截断、超时、取消和 deny 名称可见性。格式及差异检查通过。`scripts/dev-install.ps1 -NoPathUpdate` 构建并安装到默认 `.cargo/bin/codebase-agent.exe`，helper 按既有流程同步安装。MXC 源码、依赖和锁文件未改变；用户尚未复测。

## 已实现与验证

权限层为工作区根直属四类元数据生成缺失路径只读规则；额外写根仍按存在性处理，不递归扫描嵌套同名目录。新增统一 read 判定及无后端依赖的只读快照。

RepositoryBinding 保留身份和根内路径解析；RepositoryAccess 组合会话权限并集中落实实际读/枚举。四工具移除旧名称名单，保留根内相对路径、只读、文件限制与分页。权限快照独立于命令；主入口和恢复在各平台接线，子方继承冻结快照。旧名单可读与缺失元数据规则均有先红后绿的定向测试证据。

常规 `cargo test --locked --offline -p codebase-agent --all-targets -- --test-threads=1`：1028 通过、0 失败、25 忽略，日志在本地 `local/permission-migration-regression.log`。随后权限单测 18 通过；仓库工具 17、读取 5、模型接口 3、会话权限 2 通过；仓库绑定 4 通过、1 既有忽略。非 Windows 接线仅静态核对，未做该平台运行验证。原生测试须另计，普通全量不会执行 ignored 用例。

独立轻量审阅未发现仓库访问迁移的阻塞问题；不包含恶意并发链接替换或全部硬链接身份防护保证。

## 实测问题

固定参考：Codex `59cd242d5ea7464c8450b9f50a802ffdba0a7407`，MXC `6cd3d58f05d3447e67109cfb75e042803b843ca4`。

- 缺失的 `.git/.agents/.codex/.aws` 作为 readonly 传入原生后端：首次创建目录、创建普通文件、创建目录后写入子文件均成功，12 个场景违背预期。普通路径与 verbatim 路径结果一致。
- 同一权限快照下，由宿主在下一次启动前创建对应目录或普通文件：可读取，修改受阻，8 个场景符合预期。说明已存在对象的只读有效，不能概括为整个只读机制失效。
- 缺失显式 deny 在创建阶段即被阻断，宿主确认目标不存在，不能概括为所有未来路径限制都无效。
- 既有 junction 的 literal 与 canonical 路径同时提交现有 DTO，两个入口的只读/deny 均生效；未据此宣称自动追踪运行期重定向。
- 独立命令探针证明 deny 内容读取失败，但 PowerShell/.NET 父目录枚举仍可看到名称；四工具主动过滤名称并保留聚合跳过计数。进程捕获异常后 exit 0、rejection null，不等于读取成功或无沙箱限制。

初次严格原生回归曾因首次创建成功而失败；最终按用户接受的 Codex 行为改为特征验证，分别断言缺失路径可创建、已有路径不可改、显式 deny 不可创建，并核对实际文件内容。

## 用户实机验收与宿主核验

针对 `2a7871d` 准备的独立夹具，用户 Agent 已完成命令与四仓库工具的只读、deny、分页过滤、junction 别名、稳定外部文件、已有与缺失根元数据路径，以及两个子 Agent 目标的当前快照检查。报告列出的实际用例通过；运行二进制版本沿用宿主标注，没有由测试 Agent 独立核验。

宿主随后比对原始 SHA256：全部九个原始文件保持不变，包括 Agent 无权读取的两个 deny 文件；新建 `.git/.codex` 文件内容均为 `ACCEPT_CREATED`。已保存原报告和宿主核验结果到本地 `local/permission-acceptance-2a7871d/`，恢复测试前权限配置并保留其他配置，移除测试夹具、链接和合成元数据目录。

权限变更、当前会话冻结、新建/重开及恢复生命周期仍未完成本轮实机验收；子 Agent 当前两个目标的通过不能替代这些场景。命令退出码没有被单独用于判定权限，结论依据具体异常、工具错误码和内容对照。本次验收不等于关闭整个 0009。

## 曾验证的候选：最终未采用

每次启动物化时，把当前不存在的 readonly 路径暂映射为 native deny；已存在仍 readonly。候选测试请求的 21 个场景通过，并同时检查普通工作区写入与外部已授权读取，不创建占位目录，不改变权限层规则为永久 deny。

需要明确的取舍：若宿主在同一命令运行中创建该路径，那个命令仍会拒读它，直至下一次启动重新物化。另须检查缺失只读路径下显式更具体写授权等冲突，不能静默扩大或缩小已接受权限。后端尚未修改，未安装本轮产物。

## Codex 对照

`protocol/src/permissions.rs:860` 无条件生成项目根四类只读符号规则；Windows `mxc-sandbox/src/policy.rs:180` 将保护名称转换为 carveouts，并在 `:213`、`:286` 写入原生 readonly_paths。此链尚未找到 missing-readonly 转 deny 的既有处理；未运行完整 Codex executor，不能直接宣称其所有入口都有同一实测缺陷。

完整 MXC 启动链另经独立核对：`windows.rs::run → policy::build_request → native::launch → BaseContainerRunner::spawn`，没有预建保护目录。固定 MXC 的 `base_container_helpers` 将三类路径传入 PSEC；公开 schema 没有独立的“未来路径只拒写”字段，系统 API 内部实现不在此仓库，不能从源码推断内核原因。

旧 Windows 后端 `windows-sandbox-rs/src/allow.rs:28` 仅为已存在的保护子路径加入限制，`:359` 的 `skips_protected_subdirs_when_missing` 明确测试缺失时跳过。`deny_read_acl.rs:59` 则为显式 deny-read 预建目录并安装 ACL；这属于另一后端和拒读语义，不能当作 MXC 的只读补救直接复用。

其他平台已有针对首次创建的适配：`sandboxing/src/seatbelt.rs:555` 同时排除精确路径及子路径，并按元数据名称生成匹配；`linux-sandbox/src/bwrap.rs:1222` 对缺失只读路径生成合成只读挂载，元数据名称使用只读空目录。可复用的是“权限意图稳定、后端单独兑现缺失路径”的分层思路，不能把 macOS/Linux 的系统调用直接搬到 Windows。
