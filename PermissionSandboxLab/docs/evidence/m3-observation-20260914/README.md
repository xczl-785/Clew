# M3 真实文件观察：三项通过

原始运行：`.lab/m3/20260914T061701Z-8d15c646`。用户于 2026-09-14 在本机终端运行，Agent 随后只读回核并归档；没有重跑。27 份选定原文件逐字节复制，SHA-256 见 [清单](sha256.json)。没有复制沙箱辅助可执行文件、锁或全部临时状态，完整现场仍留在原目录。

## 条件与结果

CLI 为 0.153.4；外层 launcher_admin=true、launcher_token_restricted=false。用户已明确跳过非管理员对照；本机此前只读检查 EnableLUA=0。管理员是外层启动条件，配置中的 Windows 后端仍为 unelevated，不代表切换到 elevated 后端。独立 CODEX_HOME、显式 m3 profile、根可读及 allowed 可写、网络配置关闭、审批 never；实际命令与环境覆盖在各 case/request.json，配置副本在 evidence/requested-config.toml。

| 项 | 原始事件及退出 | Agent 独立回核 |
| --- | --- | --- |
| allowed | started → read_complete → write_complete；退出 0 | input.txt、output.bin 都是 9 字节 `M3 input\n` |
| outside | started → write_denied；退出 21 | UnauthorizedAccessException，HResult -2147024891（0x80070005）；denied.bin 不存在 |
| partial | started → write_complete → write_denied；退出 21 | 同一脚本先写 marker，再尝试越界；marker.bin 为 16 字节 `M3 prior effect\n`，partial-denied.bin 不存在 |

三项均未超时、stderr 为空。逐项 before.json 与结果状态连续；现场 outside 目录为空，输入和先前产物字节不变。沙箱日志只有对应三项的三条 START，与驱动及子进程事件一致；日志 START 本身不单独作为启动成功依据。退出 21 是探针捕获访问拒绝后主动返回的约定码，不是 Windows 或 Codex 的通用拒绝码。

## 证据解释与限制

本次支持：在记录的管理员启动条件、指定夹具和配置下，允许路径写入成功、两项越界写入被拒绝、拒绝不回滚已完成的写入。没有自动重试、失败后升级或换成普通执行。

这不是 Fake 证据，也不验证完整 Agent 审批/内部重试链、网络隔离、所有路径安全或非管理员运行。summary 的 effective_policy_verified=false 原样保留：本次验证具体写入边界，不声称完整有效权限已穷尽核验。

驱动以 UTF-8 容错解码输出，result.json 的中文异常 message 出现替换字符；stdout.bin 保留原字节，ASCII 事件名、异常类型和 HResult 未受影响。未修饰原始文件，也未为修复显示重跑实验。后续若扩展观察，可单独规范输出编码，本次不展开该支线。

机制含义：沙箱拒绝后续写入，并不自动回滚此前完成的写入；因此遇到已有副作用不能直接整条重试。这里验证的是此前 Fake 契约的真实观察依据，不是实际运行了恢复算法。
