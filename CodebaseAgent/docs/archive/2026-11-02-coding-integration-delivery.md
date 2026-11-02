# 008 编码能力技术交付

2026-11-02记录本次M1–M3实现和M4受控原生链路验证。真实模型体验与学习者理解复核尚未完成，本文不关闭008；当前动作和四项复议触发只看[STATUS](../STATUS.md)。

## 对照已确认范围

用户选择复用现成apply_patch，纳入单Call多文件和Turn累计净差异；删除/移动、整体审阅、长交互执行及多Agent编码集成的剩余差距延期，008结束后主动讨论。

交付的`apply_patch`接受完整补丁，开放Add/Update，先完整解析并预检目标，拒绝Delete/Move及未获准目标。复用Codex `59cd242d5ea7464c8450b9f50a802ffdba0a7407` 的解析、匹配、应用delta及TurnDiffTracker，剥离上游执行服务/核心Agent耦合，经CBA受控文件系统执行。来源、许可证及修改说明见[组件UPSTREAM](../../crates/coding-patch/UPSTREAM.md)。

公共写权限每Call冻结readonly存在性，访问层落实仓库相对路径、有效权限、文本大小及对象检查；拒绝symlink/junction/reparse和多硬链接文件。原四个读取工具职责、009命令沙箱、Session权限快照和继承保持原分工。

编辑结果保存真实delta/精度/部分失败，TUI显示单次和Turn差异，保留原参数/结果。get_turn_diff提供有界当前Turn查询；不同Turn/Session/父子不混算。恢复不重放旧补丁，历史不是文件备份。

## 轻量复核发现与修正

M2后复核发现两项真实问题并修正：

- 引擎可因同Call反复修改大文件而积累大量旧内容。新增执行期8 MiB源文本读取预算，耗尽后停止后续访问（含Add的读取失败容忍路径），保留实际前缀；Turn累计另有16 MiB观察预算，含文本和路径/元数据估算。
- 两次补丁之间的外部改动可能被混入Turn净差异。累计器比较传入delta前像与已观察当前内容，断裂时失效并释放缓存；不把Shell/用户修改当成本工具变化。单次编辑仍保留自己的实际结果。

两项都有先暴露错误再修正的回归证据。没有扩展到全仓审计、自动撤销、跨文件事务或跨进程文件锁。

## 验证证据

| 验证 | 结果与范围 |
| --- | --- |
| `cargo test --offline -- --test-threads=1` | 1083通过、0失败、26忽略；默认package完整串行回归，含10项编码整链、10项写访问和5项新增UI检查。复用组件不是默认member，另列下一行 |
| `cargo test --offline -p coding-patch` | 33通过；格式/匹配/换行、多文件前缀、实际delta/精度及累计连续性 |
| 持久失败定向检查 | `patch_obeys_call_before_effect_and_fail_stop_after_output_persistence_failure`通过：Call未耐久不写，Output失败后保留已发生文件变化并fail-stop，恢复未知 |
| Windows原生链路 | `native_patch_check_and_failure_keep_the_same_actual_changes`显式运行通过：真实文件读取→双文件Patch→MXC检查退出0→故意检查退出7→Turn差异；文件与资源回收事实核对 |
| 格式与差异 | `cargo fmt --all --check`、`git diff --check`通过 |
| Clippy | 普通`cargo clippy --offline --all-targets`成功，保留既有警告；严格`-D warnings`被原有agent/skills/subagent/UI等lint阻断。新增组件严格Clippy通过，本次新增编辑/访问/UI代码未报告警告。不为此修改无关旧代码 |
| 安装脚本 | 现有Windows与Unix模拟安装测试通过，先红后绿覆盖coding-patch许可证/NOTICE/UPSTREAM复制和缺失源通知提前失败；PowerShell语法、bash -n通过 |

全回归将LOCALAPPDATA指到本工程忽略目录`local/test-appdata`，不改真实配置。第一次使用默认目录的CLI测试因外层受限环境不能写日志而出现3项stderr断言失败；隔离目录下13项CLI全部通过并包含于上述最终全回归，不将第一次环境失败隐去或计入最终失败数。原生日志位于忽略目录`local/coding-008-regression.log`，Clippy日志为`local/coding-008-clippy.log`；这些本机日志不作为跨机器必需资产。

原生命令测试在外层受限工具环境中首次返回backend_unavailable、not_started且资源已回收；经工具自动审批，在外层隔离之外运行同一个新建临时夹具，由MXC自己建立受限进程，随后通过。没有在产品中增加裸跑或回退分支，没有触碰真实工程文件。

## 构建安装与剩余验收

已执行`scripts/dev-install.ps1 -NoPathUpdate`，应用及MXC helper构建安装成功，PATH未改。安装到本机用户Cargo bin；安装应用与`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`的SHA-256一致。通知安装到`bin/licenses/coding-patch/`，含LICENSE、NOTICE、UPSTREAM.md。

已准备独立本机样本`local/coding-008-sample`，普通Python函数及已有普通输入测试，供真实模型修改实现并新增空输入测试。步骤见[体验指南](../guides/coding-edits-testing.md)。样本尚未作为真实模型成功证据，也不替代真实终端和学习者理解验收。

后续需要验证实际模型能否顺利使用工具、修改/检查/差异阅读的体验，以及学习者对权限、部分失败、取消、未知恢复和Turn差异边界的理解。技术完成与实践关闭分开；四项Deferred仅在008关闭时拉回讨论，不因本次安装自动开工。
