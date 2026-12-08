# 命令执行策略交付记录（2026-11-06）

历史说明：分批交付证据，保留当时测试、限制与安装指纹；其中“待体验/尚未验收”是对应交付时点，不是当前待办。后续用户体验通过与未覆盖范围见[收口记录](../closed/2026-11-06-permission-approval-ui.md)。本次文档整理未重跑这些代码测试。

本页只记录本轮实际实现、验证与限制，不承担当前门禁。当前状态见[STATUS](../../STATUS.md)，行为权威见[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#审批与三档)，已确认范围和Codex裁剪见[渐进计划](command-execution-policy-plan.md)。用户在解释Full危险拒绝后确认按工作节奏推进；未重新改变三档或命令资源权限模型。

## 实际交付

P1公共准入提交为`6458bcf`：`AdmissionDecision`三态先于Full／cache，政策禁止返回独立`Forbidden`与`PolicyDeny`，无人工／模型决定、未启动并附有界原因。原Action携带宿主准备的策略版本，在broker同锁消费判定前复验，避免准备期间切档把旧Full禁止错记成新Ask决定；原等待后校验与最终`commit_start`继续保护后续窗口。

P2–P3新增无状态`tools/command_policy.rs`，使用内置PowerShell／Bash grammar识别实际调用、常见复合与有限包装；危险文本打印不作为执行。未知程序／无法完整解析的脚本保留完整调用fallback，未命中危险和资源需求时普通执行。可识别包装超过8层沿固定Codex保守判定，原因说明分析上界。原五条整串白名单的特殊职责已删除。Ask／Auto普通命令直接沿原沙箱与Worker运行，危险分别交人工／模型，Full危险禁止；显式写根／联网等仍要求资源审批，命令Allow不授额外资源。Host分析原因和模型申请理由分来源展示，实际执行原参数不被分析重组。

P4保留取消、迟到决定、父子／Session批准隔离、原始参数核对、Worker容量和进程监管；模型通过World State获知新行为，三语Full提示明确命令策略仍适用。未建设持久规则／prefix、显式Allow绕沙箱、自动失败扩权、网络代理平台或新执行后端。

解析依赖锁定为tree-sitter 0.25.10、tree-sitter-bash 0.25.1、tree-sitter-powershell 0.26.4，官方包metadata核对MIT；通过本地C工具链构建，运行时不依赖Node、Codex源码目录或外部解析服务。分析实现为本项目独立实现，未复制整个参考模块。

## 测试先行与两次复核

- P1先以三档禁止、已有Session批准及回执测试复现失败，再接禁止处理；补旧准备版本在三态下均立即Stale、不产生错误PolicyDeny的真实broker回归。审批领域28项通过。
- P2先以POSIX强制删除、Windows强制删除／URL外部打开样例复现失败，再接解析实现。三个矩阵测试覆盖常见包装、复合、打印文本、空quoted参数和上界。
- 第一轮轻量复核修正PS `-Filter`被POSIX短旗误识别、PowerShell `-Command`未引用尾部漏判、WriteLine打印ShellExecute误报；对应样例先红后绿。包装上界与Codex固定行为核对后在契约中明确，不扩大为未知程序普遍审批。
- P3先以普通命令仍受五条清单限制的测试复现失败，再移除特殊白名单；实际Registry调用链验证原参数与资源审批。
- 第二轮轻量复核未发现公共准入、原始Action、Full／cache次序或资源扩权阻塞问题；真实原生效果由下列夹具单独验证。

最终检查：

| 检查 | 本轮结果 |
| --- | --- |
| `cargo test --locked --lib` | 460通过，包括8项本地化、策略／broker／资源与原有核心回归 |
| `cargo test --locked --bin codebase-agent` | 658通过、19项既有条件忽略 |
| `tests/command_policy_admission.rs` | 4项常规通过；显式执行1项Windows原生用例通过 |
| `tests/approval_admission.rs` | 5项常规通过；显式执行1项Windows原生扩权保留deny用例通过 |
| `tests/permission_boundaries.rs` | 4项通过、2项既有原生条件用例本轮未重跑 |
| 格式／文档／差异 | rustfmt、限定链接与差异检查通过 |

危险测试一律由Spy拦执行准备，故即使策略出错也不会把危险命令交给真实shell。Windows原生测试只操作独立临时目录：Ask／Auto无reviewer执行普通脚本，允许文件只追加一次，而预建denied文件无法覆盖，退出非零、PolicyAllow且实际接纳启动；没有审批等待、回滚或失败重跑。另显式批准的额外写根仍保留原deny。两项原生测试使用已有MXC helper，未改helper实现或沙箱后端。

## 集成时发现的生成器问题

新增tree-sitter的build依赖启用了serde_json `preserve_order`，使原本隐含依靠JSON Map字典序的本地化函数参数改变顺序，已有界面编译暴露7处类型错误。修正在生成源头：build.rs显式按BTreeMap排序参数，保持原调用契约，不改界面调用以追随偶然特性。新增同类型参数的语义回归，防止仅交换两个text参数时静默串位；完整库和应用随后通过。

## 保留边界

本机验证Windows；POSIX分析矩阵虽已运行，不据此宣称macOS原生shell／Seatbelt或TUI验收。未调用真实模型，独立reviewer实际接入质量／成本仍待体验。危险判定是有限规则，不证明任意脚本／程序安全；普通程序失败不是自动扩权理由。技术交付不替代用户实际对话与理解验收，范围外能力仍由[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#三级权限审批的范围外增强)维护。

## 安装指纹

使用`scripts/dev-install.ps1 -NoPathUpdate`完成debug主程序与既有helper的独立构建安装，未修改PATH。构建产物与`C:\Users\Admin\.cargo\bin\codebase-agent.exe`的SHA-256一致：`8BA88AB5FB4E687E770533849F561AE660E52A28C817361C9940FD0034F07D3C`。本轮未修改helper代码，不以新分析库替代沙箱后端。
