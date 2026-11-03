# 2026-11-03 macOS 沙箱提取与接入

本记录保存本轮交付范围、来源、修正与命令级证据，不代替[当前状态](../STATUS.md)或[权限执行契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)。用户授权按既有Windows提取方式实施Mac版，允许subagent分工；提取阶段未提交推送；用户随后明确授权接入验证通过后提交推送，Codex参考源码仍只读。

## 结果与实施边界

Mac应用通过独立`restricted-execution-seatbelt` crate调用系统`/usr/bin/sandbox-exec`，模型命令由固定`/bin/sh -c`以独立argv执行。新建、恢复及子方沿现有Session装配接入，复用Worker/Exclusive、History、命令身份、增量输出和poll/stop。Windows保持现有MXC后端及`MxcExecutionAdapter`兼容名，新增平台中立`ExecutionAdapter`；Linux不注册命令后端。

沿用Windows提取的方法而非历史目录：先固定来源/依赖及行为，独立模块与真实夹具通过后接CBA，并分别核对模块、应用、安装和来源材料。历史方法见[Windows任务书](../../crates/restricted-execution-mxc/docs/codex-mxc-extraction-task.md)、[来源清单](../../crates/restricted-execution-mxc/docs/SOURCES.md)、[忠实度复核](../../crates/restricted-execution-mxc/docs/extraction-fidelity-review.md)。新模块直接放在现有CBA workspace，不重建已经退役的并列工程。

固定Codex来源`013972416711fafcc05fee618d42d22d1a4e3c7c`；本轮开始CBA仓库HEAD为`278016c373502bff173fc31d6c390baeb2b2b1c6`。具体原文件Git blob哈希、提取/替换/未迁入分支见[Mac SOURCES](../../crates/restricted-execution-seatbelt/SOURCES.md)。四份SBPL原资产保持原字节；权限/路径/进程类型解耦后无Codex路径、CLI或MXC运行依赖。源码提取、改写与新本地输出管理明确区分。

## 真实差异与必要修正

- Mac缺失readonly也阻止首次创建。宿主编辑同步采用该边界；Windows原首次创建例外不变。
- Mac未来大小写/Unicode组合别名采用保守限制匹配，不以折叠授予write；歧义配置拒绝。编辑`.GIT`绕过先红后绿，命令和编辑均有对应夹具。
- 更具体的write可覆盖readonly父目录，deny不能重新开放；平台兼容/临时规则不能重开用户限制。`/dev/null`只读反例先红，增加显式操作deny后绿。
- 带括号、花括号、引号及Unicode的绝对字面目录不被误当glob拒绝，取得红绿；glob本身未引入。
- Mac结果`reclamation_scope=process_group`，Windows为`job_tree`；直接child退出、原组清理及输出reader完成分别表达。
- 独立审查发现leader提前reap后的PGID复用窗口：改为waitid(WNOWAIT)观察退出，保留leader身份，原组无其他成员后先永久retire再reap，后续禁止再signal该编号。组查询失败保留未知。
- 未迁入上游逐成员PID信号fallback，避免getpgid与kill之间成员PID复用误杀。真实组信号EPERM明确失败；已退出的leader-only组直接retire/reap，不做冗余signal。
- Mac权限摘要及模型工具说明准确说明Seatbelt与sh，不再沿用Windows卷快照/PowerShell描述。

上述反例由实现方或独立审查提出，均保留定向红绿日志；审查最终确认提出的3项P1及1项P2关闭。静态复核不替代原生测试。

## 验证事实

环境：macOS 26.5.2 / Apple Silicon，Rust 1.93.1，已有Xcode工具链。原生夹具使用新临时目录、可控进程及本机网络端点，没有系统组件安装、权限扩张或裸跑降级。

| 命令/检查 | 实际结果 | 证据上限 |
| --- | --- | --- |
| `cargo test --locked --offline -p restricted-execution-seatbelt` | 27通过、0失败、0忽略；包含14策略测试、8原生执行、5输出/身份测试 | 已命名Mac场景，不是通用沙箱安全保证 |
| `cargo test --locked --offline -p codebase-agent --test run_command_macos` | 2通过 | 真正Agent→run/poll/stop、有界输出、停止和scope；无外部真实模型 |
| 发布前应用入口补验 | 新建/恢复/子方工具注入1通过，实际spawn→子方Seatbelt命令→父wait→持久历史不重放1通过 | 本机脚本化HTTP模型，不是外部真实模型 |
| `cargo test --locked --offline -p codebase-agent --lib restricted_execution` | 最后生命周期修正后13通过 | CBA执行适配与续接回归 |
| `cargo test --locked --offline -p codebase-agent --lib permissions::tests` | 17通过 | 权限与未来别名，不替代系统限制 |
| 首次完整`cargo test --locked --offline -p codebase-agent --no-fail-fast -- --test-threads=1` | 1134通过、14失败、15忽略 | 包含本轮需要更新的1项旧readonly测试；不能称全绿 |
| 定位并修正Mac readonly测试后，完整回归显式排除下列13项已复现基线失败 | 1137通过、0失败、15忽略、13过滤 | 不是不加过滤的全库通过；最后生命周期收尾后再次跑模块及应用定向检查 |
| `bash scripts/tests/dev-install.test.sh` | 通过，包括Mac来源/许可递归安装、缺件不替换旧程序 | 模拟编译器，只验证安装行为 |
| `CARGO_BUILD_JOBS=6 CARGO_NET_OFFLINE=true bash scripts/dev-install.sh` | 原生debug构建安装成功；最后重跑确认最新源码和许可已替换 | 不等同真实模型任务/用户体验验收 |
| 安装产物hash、48份依赖许可hash及隔离HOME下安装版`logs`启动 | 通过，见`installed-receipt.json` | 二进制与来源许可包装，不是真实模型任务 |
| `cargo fmt --all -- --check`、`git diff --check` | 通过 | 静态检查 |
| Mac/Windows过滤后的Cargo metadata | Mac根依赖Seatbelt/unicode-normalization；Windows根依赖原MXC，无Mac依赖 | 依赖边界证明，不是Windows原生构建或运行 |

基线复现方式：用未修改HEAD的`git archive`在同外置卷解包到忽略的`local/mac-extraction-baseline`，HOME未变，仅精确跑失败组。11项SIWC wire测试同样因`UnsupportedPlatform`失败；hardlink测试同样OS45不支持；配置路径测试同样`invalid application config path`。独立基线解包产生的AppleDouble已核对文件头后可逆隔离，原生产checkout未借机清理。

完整回归过滤命令：

```sh
cargo test --locked --offline -p codebase-agent --no-fail-fast -- \
  --test-threads=1 --skip model::siwc::wire_tests \
  --skip repository::edit::tests::hard_link_alias_cannot_modify_a_protected_object \
  --skip config_store::tests::bound_repository_writes_are_rejected_before_any_directory_or_lock_creation
```

发布前新增`publish-session-entries.log`与`macos-child-factory.log`分别证明应用入口及父子实际命令链路；`publish-cba-regression.log`保存本次提交前的宽回归：1139通过、0失败、15忽略、13过滤，显式排除同样13项既有失败。

原始本机日志位于忽略目录`local/mac-extraction-verification/`：`seatbelt-final.log`、`cba-command-final.log`、`cba-execution-final.log`、`permissions-final.log`、`cba-tests.log`、`cba-final-excluding-baseline.log`、三份`baseline-*.log`及`baseline-summary.txt`、各反例红绿日志、安装日志。新模块的来源/依赖inventory与许可进入版本管理和安装包；本机缓存/日志不作为可分发源码。

## 效果和未覆盖边界

本机debug程序安装到`/Users/zhengpanpan/.cargo/bin/codebase-agent`，安装附带新模块来源、原始NOTICE与实际依赖许可。没有修改shell配置/持久代理或Codex参考仓库。本轮Git发布获用户单独授权，提交与远端推送事实以Git记录为准。

主动setsid脱离原组的后代仍继承Seatbelt，但可能存活；若其持有输出管道，测试确认回收保持未确认，夹具显式清理后才完成。宿主hard-exit自动回收未承诺、未验；不是Windows kill-on-close Job等价实现。文件内容deny不额外承诺禁止执行缓存的系统程序或完整隐藏存在性。

Windows原生构建/回归需在支持MXC的Windows环境另验，本轮只有源码和依赖图边界核对。真实模型使用、用户体验/理解验收尚未完成。Linux、PTY、stdin交互、托管代理、持久后台服务、Mac保护凭据存储不纳入本轮。13项既有平台/外置卷失败已保留证据，不因本次沙箱交付而关闭。
