# 请求前缀专项：可复跑基线与接纳边界

仅 CodebaseAgent。对照基线 `5c7533b`，合成仓库、持久线程副本和本地回环服务；不接触真实账户、付费模型或真实对话。以阶段 0/1 保留迁移前证据，阶段 2 记录替换后的配对结果。测试不代表真实远端能力或计费。

## 最终请求对照

在 `CodebaseAgent/` 运行 `cargo test --locked --lib prefix_baseline -- --nocapture`。表内是阶段 0/1 的固定基线，当前测试另核下方阶段 2。用例进入生产适配器，接收端读取实际 HTTP JSON；比较有序输入、顶层工具和固定部分，不比较 JSON 对象键顺序。测试仅输出首差位置、公共前缀长度、角色、计数/缺失。合成 SIWC 仅回环；官方 SDK 的原生增量资格单独无网络核对，不能由接管回环推定官方服务可用。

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


## 阶段 2：规则轮次冻结和类型化替代

用同一个生产回环夹具做 A/A 和单一改动 A/B。A/A 完整 JSON 等值，模型/URL/身份/固定指令/工具层不动；同一会话内只改一条项目规则：

| 最终适配器 | 旧输入长度 → 新输入长度 | 首个差异 |
| --- | --- | --- |
| OpenAI SDK Responses、Custom Responses、DeepSeek Responses | 5 → 6 | index 5，新增独立 user 规则；原五项等值 |
| SIWC Responses、Custom Chat | 6 → 7 | index 6，新增独立 user 规则；原六项等值 |

- 同 Step 服务暂不可用而重试过程中改文件，实际请求完整相等；下一个真正轮才读新规则，不变不重复。Session 和普通 History 不被重建成另一段聊天。冷恢复若缺曾发送的合法旧版本，则不用伪造前缀；同身份/同单一版本可以续用，A→B→A 丢 B 冷重建时按新代次，仅当前 A，不重发 B。普通对话与原生回放身份仍在。
- 真实 JSONL 只存版本身份、代次和投影作用域；不存规则正文。空覆盖、删除、拒读规范路径、坏编码分别处理；无权/坏编码均不向模型发送，旧正文不做兜底。规则不是授权，不能让真实工具读被拒文件。记录抓取基线阶段全部只用合成数据。
- 真父子 Chat 回环走了同一父轮中的 spawn、等待、再 followup：首子轮继承父已冻结 A，独立子轮读同一授权来源的新 B，父仍保持同轮 A；子真实读取被拒绝的文件仍失败，两个子轮持久记录不存规则正文。
- 真实模型摘要后首差变为 index 0：Responses 现在是从旧 user 首项进入新摘要（DeepSeek system，其余 developer），Chat 是新摘要入 system。规则冻结、摘要本身和恢复下一请求由既有容量与 checkpoint 准入，不是为了命中缓存放弃压缩。
- 本轮 Rust 入口支持 `cargo test --locked --test project_rule_prefix_lifecycle --test project_instructions --test instruction_discovery`，模型适配器运行 `cargo test --locked --lib project_rule_projection_tests`。另有标准、自动、手动和旧模型降档摘要、显式 Skills、Thread 有界校验。只有 Mac 合成回环；Windows 和真实厂商缓存收益未验证。


## 阶段 3/4：工具声明、退出旧路与验收边界

| 实际变化 | 路由策略和验证 |
| --- | --- |
| MCP 增、撤、同名 schema 改 | 原生路线追加合法声明/撤回；固定分派保留顶层入口，在历史尾增目录；不支持两者的已接纳直声明路线更新真实顶层 MCP 声明，保留其它顶层项及全部旧聊天和 Call/Output 顺序，不要求先压缩。用真回环模型与两套 MCP 服务核新版真的导向新版、旧参数及撤回目标不发新调用；冷读实名账本，只有直声明路由记录顶层替换。 |
| Native 混合旧窗口与切接入 | 不把让旧工具“不再可执行”的校验删成任意派发，也不把已有工具项移动到顶级制造重复声明。继承了只可增量的混合旧窗口有已证的历史兼容责任：不能在相同旧位置伪造工具替换；进入新的压缩窗口可按实际当前目录建立完整声明。真正 Responses 原生项保持作用域或拒不兼容回复。 |
| Skills / 权限 / 环境 | Skills 目录沿同一 World State 增量，方法正文仍按需授权；权限状态变化由既有审批宿主和实际工具判定，而不是读取旧描述即授予。环境来自绑定项目与宿主平台：日期、shell 某个 cwd、任意环境变量当前并非独立自动重写项，不增加新监视。 |
| 压缩 / 模型选择 / 媒体 | 压缩是有意重建；改变接入或身份时不能复用未证明等价的规则或原生媒体。MCP PNG 仅当前实际采样路线和轮次的合法结果，不外加附件写盘、权限转授；审批模式改动并非撤回同轮已接纳结果。小窗口降档仍有既有边界：冷起时核对已存 profile/service/model/protocol 等，但旧配置被原地编辑时无法证明可移植历史的摘要接收端 URL 未变；本次不借机改旧模型续跑授权模式，不给那个摘要发送本次规则正文或图片。 |
| 成本 / 平台 | 本地对照记录缓存 read/write 缺失与 0，字段/首差/范围都可复跑；没有真实计费、命中率、延迟收益数据。Windows 不是 Mac 回环的同义词，独立待验。 |

旧项目规则前置 carrier、重复独立预算路径及此前未接纳的共享临时工具前缀已经退出普通请求；保留历史工具回放与持久只读兼容，因为有真实消费者。新的版本/标记记录由当前程序读过去，旧版本不承诺读取迁移后的记录。遇容量、取消或写入失败不安装该基线，只有已接纳候选能推进。日志只记录静态的基线变更原因和可用的既有 checkpoint 标识，不打印规则、工具参数或密钥。

阶段 3 入口：`cargo test --locked --test request_prefix_host_state`、`cargo test --locked --lib direct_mcp_prefix_tests`，以及同一五路 `prefix_baseline`。Stage 4 额外验证撤回规则后不能继续使用旧容量计量基线。


### Windows 试用入口（未代测）

更新已交付版本并用 `CodebaseAgent\desktop` 的 `npm.cmd run dev` 组合匹配的 Rust 与桌面。用独立测试仓库建立一份 `AGENTS.md`，在同一对话轮与轮之间将无害、易识别的项目约定 A 改为 B；新轮应使用 B，不需要重开。两个版本使用相同任务并只改这一条；如需观察严格的线上输入差异，执行上面的合成回环，勿把真实模型未遵守单条指引当成无投影事实。再次打开测试对话，应保留真实对话，不能凭冷恢复保留旧规则假称命中。若测试坏编码/禁止读取，桌面应明确说规则未读、请求未发，不应清理未接纳的草稿。缓存收益只看服务真实回报，不用界面响应时长作替代。
