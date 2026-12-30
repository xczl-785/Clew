# SIWC服务端错误分类与安全诊断

2026-11-02。用户在008累计差异补验中再次遇到“响应不符合当前协议”，要求补充处理、安装替换并提交推送。当前阶段及未关闭问题归[STATUS](../STATUS.md)，稳定规则见[模型协议规则](../../capabilities/model-protocols.md#行为规则)。此次不关闭008，也不宣称修复服务端错误的根因。

## 证据与原因

本机日志`cba-log-31384-1793611824737186500-0000020759-00000000000000000000.jsonl`在17:32:58.895记录Turn 1 / Step 6 / Attempt 1的第4个流事件：stage=stream_event、kind=error、reason=model service returned error，error为对象。此前list_files、三次apply_patch及一次get_turn_diff均有成功Output，修改已保留；失败发生在之后模型请求，不重放补丁。完整关联身份与旧未知事件证据保留于STATUS对应专题。日志有文件锁，用户正常退出后只读读取，无强杀或改写。

原桥接层只识别部分服务错误码，其他error对象落到通用协议错误路径，被映射为InvalidResponse/ProviderResponseParse。旧诊断没有保存错误码，无法还原服务端具体原因；此次与之前unknown Responses event不能直接认定同因。

## 修改边界

- `src/model/siwc/stream.rs`：已知错误保留原有分类与重试属性；未分类的error/response.failed错误对象返回Unavailable、独立SiwcServiceError事实、无协议失败reason，且不标记transient，不自动重试。格式错误、缺失error对象及未知事件仍拒绝，成功回复仍须既有完整终态验收。
- `src/model/failure_facts.rs`、`src/model/mod.rs`、`src/access_diagnostics.rs`：贯通独立服务错误事实、静态服务错误日志和三语提示“模型服务返回错误，具体原因尚未识别；请查看诊断日志中的错误码”，不归因到网络、账号或协议设置。
- `src/model/siwc/diagnostics.rs`：新增WARN事件`temporary_siwc_service_failure`；沿既有会话/Turn/Step/attempt上下文，stage=stream_event、kind为受限事件名、sequence为流序号，result只包含code/type。每个标识符最多64字节，仅小写ASCII字母、数字、下划线、短横线及点；缺失/null记absent，非法/超长记invalid_or_oversized。完整摘要小于160字节，不因日志字段上限整项丢失。message、param、未知字段和错误对象原文不记录、不展示；可匹配格式的code/type属于服务协议元数据，并非任意错误正文。

此处保留临时诊断以支持下一次真实复现，已有未知事件诊断仍在。处理没有新增真实模型调用、依赖或协议全局放宽，没有修改用户案例文件及网络权限。

## 验证及后续

新增离线事件回归先失败于InvalidResponse与期望Unavailable的差异，再修复转绿；覆盖顶层/嵌套/空错误对象，已知限流/额度分类，非法错误与未知事件拒绝，有界诊断过滤及三语提示。另经本地HTTP SSE夹具验证真实SIWC传输接线收到error后返回独立事实、不携带服务端错误正文、不自动重试。

43项相关测试通过、0失败：SIWC20项、model_retry11项、access_diagnostics5项、i18n7项。`cargo fmt --all --check`、`git diff --check`及新增文档本地链接检查通过。通过`scripts/dev-install.ps1 -NoPathUpdate`构建并更新默认Cargo bin中的debug安装与MXC helper，安装EXE和`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`的SHA256一致；本轮未切换release、修改PATH或执行真实模型探测。用户授权将这些范围内代码、三语资源、契约及诊断记录提交推送；原始日志、会话文件及用户案例不进入提交。

用户继续测试时，先回读coding-diff-check现有文件，再决定继续检查的位置；已经完成的补丁不重放。若再报错，先记时间并正常退出CBA读取上述新日志事件；code/type缺失或非法时仍明确证据不足，不根据错误提示猜根因。外部服务根因及旧未知事件专题继续保持未关闭。
