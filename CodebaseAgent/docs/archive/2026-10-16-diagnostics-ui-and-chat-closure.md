# 日志、界面反馈与 Chat 分片修复记录

截止提交 `b447533`（2026-10-16），traceback-only。实现已提交不等于用户体验验收；当前动作与未完成验证只看 [STATUS](../STATUS.md)。以下保留不同阶段的结果，不将早期失败或“尚未运行”当成当前状态。

| 提交 | 内容 | 当时验证 |
| --- | --- | --- |
| `54d363e` | 日志体系与 LocalDataRoot | 旧 Responses 测试失败已在基线复现 |
| `5fcb692` | 纠正 Responses 历史投影测试断言 | 全库 639 通过 / 7 忽略 |
| `a71039b` | 移除左下角通用文本，反馈回归功能 | 全库 650 通过 / 7 忽略 |
| `b447533` | 兼容 Chat 工具调用的 null 增量 | 全库 652 通过 / 7 忽略 |

后三次全库执行均无失败；7 项忽略不宣称通过。真实探针仅验证关闭思考的 DeepSeek Flash 和 MiMo Flash Token Plan 接受工具意图，未执行工具；MiMo 默认思考额外探针超出 120 秒预算，未得验证结论。

日志行为归[日志契约](../contracts/LOGGING_CONTRACT.md)，界面归[界面契约](../contracts/INTERFACE_CONTRACT.md)，协议归[模型契约](../contracts/MODEL_SERVICE_CONTRACT.md)。原日志候选设计见[已完成计划](logging-implementation-plan.md)，不得用候选参数覆盖正式契约。

下述 target/ 路径是当时本地未跟踪输出，可能被清理，不是仓库携带的可移植证据；可复跑测试入口由能力文档维护。

## 原实施与验证记录

保留原记录的阶段用语；其中“未推送”“先说明不修复”等已由上面的提交事实取代。

修复结果：可选工具增量 id/type/function/name/arguments 的 null 均不覆盖已有值，index 仍必须有效，SdkStrict 必须实际观察 type:function，最终身份/JSON/重复 ID 校验不变。新增离线回归先红后绿，模型定向 73/73，全工作区 **652 passed / 0 failed / 7 ignored**；rustfmt 与 diff --check 通过。关闭思考的真实 DeepSeek Flash 与 MiMo Flash Token Plan 各接受一个工具调用；无工具执行、无仓库正文发送。MiMo 默认思考额外探针在 120 秒观察预算后停止，结果未验证，不视为 null 修复失败或成功的证据。证据：`target/tool-delta-live-check.txt`、`target/tool-delta-mimo-default-check.txt`、`target/tool-delta-workspace-tests.txt`。临时探针源码已清理；用户已要求提交并推送本次 bug 修复。

2026-10-16：界面调整已推送 `a71039b`。用户随后报告 MiMo 第二问协议失败；日志定位 provider_response_parse，最小真实探针复现 `tool call id is not text`。字段类型探针确认 HTTP 200，首片工具 id/name 为字符串、后续参数片为 null。共享 Chat 流聚合把 null 当坏类型；10 月 15 日 `9a3d543` 将固定接入切到该流路径后暴露。DeepSeek、MiMo API、MiMo Token Plan 与 Custom Chat 共用此路径；Responses/账号接入不经过此拒绝分支。当前修复仅兼容可选增量缺省，保持最终身份、类型、参数和批次严格准入；不执行探针返回的工具，不记录凭据或原始响应正文。

2026-10-16：用户明确要求彻底移除左下角文本，而非保留通用操作回执区。U1–U3 已实施：运行反馈归现有过程区；会话重命名、删除、读取和恢复反馈归会话弹窗；配置详情归配置管理、文件页和 F3，发送阻断与输入错误归输入区域；成功结果由模型显示和会话列表变化体现。右侧模型保留，运行中选模限制贴该入口显示，不新增模态或改变 Esc 即时取消语义。不新增全局消息中心，日志保持独立。

按 U1/U2 完成后一次轻量复核推进；指出并修正换模型成功后的过期输入错误、长错误全文入口。U3 移除 status/initial_status、文案前缀控制与左侧绘制；F3直接读取 RunActivity，长输入提示可进入 F3 完整阅读，会话读取错误与操作告警合并保留。新增 scoped_feedback_* 11/11；最终 TUI **194 passed / 0 failed / 4 ignored**；全工作区 `cargo test --workspace --no-fail-fast` **650 passed / 0 failed / 7 ignored**，退出码 0。本地输出 `target/ui-feedback-final-tui.txt`、`target/ui-feedback-workspace-tests.txt`。已执行 cargo fmt 并撤除无关格式变化，diff --check 通过。未调用真实模型，真实终端体验待用户反馈；用户随后要求提交并推送本轮修改；第二轮模型请求协议失败另行排查，查明原因后先说明，不直接修复。

2026-10-16：用户授权 subagent 实施，每 2–3 个切片由主代理轻量复核一次。已按 L0–L2、L3–L5 两批完成实施与复核，未宣称用户已验收。第一批指出短暂多进程锁竞争不应永久停用日志或触发磁盘失败退避，已改为有界重试并验证；第二批指出 WARN/ERROR 过滤不应丢弃身份 span，已将安全身份采集与事件级别过滤分开并验证。

已实现：LocalDataRoot 集中平台根和目录派生，保留显式配置与 SIWC 身份；tracing/subscriber 安全字段层、有界后台、大小/UTC日轮转、共享总量保护及活跃文件锁；Agent/请求尝试/工具实际退出与迟到/压缩/持久化/恢复/配置/认证/目录/模型切换/会话操作关键边界接线。嵌套操作保留父 ID，后台保留原身份，轮询无变化不逐次打印。logs 只读查询最近 20 次已完成运行健康；正常退出摘要不受业务过滤影响。日志与左下角独立，无数据迁移，无真实模型调用。

日志体系已作为 `54d363e` 推送。随后按用户要求单独纠正旧 Responses 测试：稳定 instructions 保持独立，压缩摘要按现有投影位于 input 首条 developer 消息，完整断言后续用户消息和 Call/Output 顺序及内容；未修改生产代码。Responses 定向 10/10 通过；随后 `cargo test --workspace --no-fail-fast`：**639 passed / 0 failed / 7 ignored**，退出码 0。完整本地输出为 `target/test-correction-result.txt`。

先前日志交付时为 638 passed / 1 failed / 7 ignored；该唯一失败已在未改 HEAD `89b305cfd5cdc93f4db8a085d5d224b6a3159440` 隔离副本复现，旧证据保留于 `target/logging-final-test.txt` 和 `target/logging-baseline-result.md`，不代表当前仍失败。

其中日志 24、数据根 3、会话目录 9、新日志 CLI 5、原 CLI 11、核心日志集成 1 均通过；bin 315 passed / 7 ignored。本批曾增加无效绑定时的额外 stderr 提示导致 3 个原 CLI 断言失败，已修正并在最终全库通过。既有 TUI 测试缺失 import 已限定补齐。cargo fmt 与 diff --check 已完成，恢复了无关 model_selector.rs 的纯格式化。合成 INFO 100 条约 16.7KB、DEBUG 200 条约 33.5KB，后台完成约 20–45ms，队列载荷上限约 16MiB；不代表真实模型吞吐或业务延迟承诺。

剩余边界：logs 不提供另一活动 TUI 的在线监控；异常退出/底层 I/O 长时间未返回可能缺尾部与健康摘要；真实文件写失败恢复已覆盖，未模拟磁盘部分写入后掉电。每次追加在后台扫描目录，大量小文件有 I/O 成本。其他平台路径策略有单测，实际进程与文件锁验证在 Windows。覆盖地图与变更影响见[日志能力](../capabilities/local-diagnostics.md)。
