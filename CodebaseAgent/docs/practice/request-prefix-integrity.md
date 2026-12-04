# 请求前缀专项：可复跑基线与接纳边界

仅 CodebaseAgent。对照基线 `5c7533b`，合成仓库、持久线程副本和本地回环服务；不接触真实账户、付费模型或真实对话。阶段 0/1 是 feature 证据，不代表规则迁移已发布。

## 最终请求对照

在 `CodebaseAgent/` 运行 `cargo test --locked --lib prefix_baseline -- --nocapture`。用例进入生产适配器，接收端读取实际 HTTP JSON；比较有序输入、顶层工具和固定部分，不比较 JSON 对象键顺序。测试仅输出首差位置、公共前缀长度、角色、计数/缺失。合成 SIWC 仅回环；官方 SDK 的原生增量资格单独无网络核对，不能由接管回环推定官方服务可用。

| 控制场景 | 实测结果 |
| --- | --- |
| A/A、只改一段 World State | OpenAI SDK Responses、Custom Responses、SIWC、DeepSeek Responses 的基准 `input` 4 项，Custom Chat `messages` 5 项。A/A 请求相同；只改能力分区时旧前缀完整，尾部仅增一项，顶层工具不变。OpenAI 系列用 developer，DeepSeek/Chat 用 system。 |
| 只改项目规则 | 同 Session 的规则仍冻结在旧值；同一已持久线程副本、相同输入的冷重建才换新值。四个 Responses 适配器首差 `input[0]`，Chat 首差 `messages[1]`；均为 user，去掉这处差异后两份请求相等。此行为属于迁移前对照，不是目标。 |
| MCP 增、改 schema、撤回 | 合成 SIWC 原生追加声明，Custom Chat 经固定 `call_mcp_tool` 发布目录；Custom Responses、DeepSeek 及 SDK 回环路由保留旧顶层，只提示无法声明。另核对官方 SDK 资格与已接纳增量的 wire 形状，这两件事不冒充实际供应商使用。 |
| 压缩成功 | 四个 Responses 首差 `input[1]`（摘要，规则仍在 `input[0]`）；Custom Chat 首差 `messages[0]`（摘要合入 system），是有意重建。旧原对话仍在 Thread，不是改写历史。 |
| 路由与计量 | SIWC 合成同身份恢复保留已接纳原生项。五条回环响应分别核对缓存字段缺失与明确零。稳定的 wire 或亲和键不证明供应商命中，也不推出真实成本或延迟收益。 |

## 一处接纳，不引入第二个管理者

- 普通请求和显式 Skills 准备复用同一预算装配。只有普通请求通过容量和取消检查后，接受实际准备时产生的那份 World State 候选；先持久化、再安装、再采样。媒体处理不更换候选；同 Step 重试用同一已冻结请求。
- 原来首次 MCP 发现后未接纳的旧顶层工具前缀可越过采样前取消串到下一轮。定向基线复现收到旧声明；现在暂存仅属于当次准备，已接受的前缀仍由 History 恢复。容量拒绝、接纳前取消及写入失败都不推进候选；已录入事实在再遇模型故障时仍可恢复。
- 在线自动/手动压缩与缩小模型续跑继续走既有 checkpoint。提交成功后低敏诊断 `request_baseline_rebuilt` 区分普通摘要、原生新上下文和小模型续跑，只写原因与检查点编号。离线管理式 compact 不查询现场。
- 冷恢复及父子各按当前保存的作用域装配。跨接入复用与降级仍以最终适配器的等价身份判断；不是给每次重建造一个管理器，也不是每次新 Session 都强制压缩。规则迁移前，不承诺恢复实际旧规则版本，不为比较前缀重新上传旧媒体。

回归入口：`world_state`、`world_state_lifecycle`、`model_retry`、`manual_compaction`、`model_downshift`、`skills_runtime`、`skills_compaction`、`m3_4_auto_compaction` 及 `world_state_commit_failure_never_samples_or_installs_the_candidate`。只有回环与 Rust 测试证据，无真实缓存计费结论。
