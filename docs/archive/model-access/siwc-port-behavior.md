# SIWC 隔离转换的行为基线

本材料对应的实施阶段已结束，保留调研基线、取舍和历史验证依据（traceback-only）。当前行为以[模型服务契约](../../contracts/MODEL_SERVICE_CONTRACT.md)及[架构](../../architecture/ARCHITECTURE.md)为准，启停只看[STATUS](../../STATUS.md)；下文旧计划不构成当前任务。

本文是独立于实现语言的行为重建和等价验收依据，不是 CodebaseAgent 当前能力契约，也不是生产接入批准。当前动作与门禁只看 [STATUS](../../STATUS.md)。实验入口是 [.scratch/siwc-port-lab](../../../.scratch/siwc-port-lab/README.md)。

## 证据与观察边界

固定来源为 Pi `7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6`，MIT；本地原件及 SHA-256 清单由实验 `SOURCE.json` 保存。没有执行真实登录、读取用户凭据或调用模型。本次采用 `reconstruct-behavior` 的先语义重建、后跨语言投影流程，并用 `scenario-walker` 检查正常、失败和边界路径。

观察层级是：传入操作的输入、产生的 HTTP 请求和交互事件、按顺序接收的提供方事件、返回值/错误、操作内存状态及资源清理。JS 对象的引用身份不是 Rust 等价条件；事件发出时的值和其变化顺序是等价条件。

| 边界 | 本轮责任 | 证据与置信度 |
| --- | --- | --- |
| 授权操作 | 生成登录参数，校验回调，交换令牌，返回凭据；显式刷新和派生请求凭据 | [auth](https://github.com/earendil-works/pi/blob/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai/src/auth/oauth/openai-chatgpt.ts)，高，源码事实 |
| Responses 转换 | 历史正规化、请求字段、工具声明及输出归约 | [adapter](https://github.com/earendil-works/pi/blob/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai/src/api/openai-responses.ts)、[shared](https://github.com/earendil-works/pi/blob/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai/src/api/openai-responses-shared.ts)，高，源码事实 |
| 相邻 SDK/HTTP | SDK 发出的请求、HTTP/SSE 解码之后的观察值；离线替身或本地 HTTP 验证 | 替身仅证明所脚本化的接口；真实网络、官方授权兼容性未知 |
| 应用/凭据 owner | 安全存储、跨请求/进程锁、自动刷新触发、安装 ID 保存、账号选择、登录后持久化、撤销 | **不在本轮抽离边界**；[auth types](https://github.com/earendil-works/pi/blob/7d75a0e3eb273dff753d49c066ea29fbe7b3b6f6/packages/ai/src/auth/types.ts) 明确 store/Models 的责任 |
| Agent owner | 工具实际执行、Call/Output 真实性、Thread 保存、压缩、主模型绑定、模型目录与 UI | **不在本轮抽离边界**；不能用转换测试声称这些能力已接入 |

这里的独立模块不是整个 Pi AI。309 行 auth 与约 1,228 行 Responses 文件的依赖闭包还包含 transcript、transform-messages、constrained-sampling、JSON 修复、Unicode/hash、错误与事件工具；最终固定源码清单核对为 25 个文件、4,636 行，原件及机械接缝逐项保留来源/哈希。Types、模型静态数据和 SDK 不能因测试替身存在而被宣称已等价移植。

## 标准化语义模型

采用三种正交模型：授权生命周期、请求 I/O 转换、响应有序归约。凭据有效期是独立数据，不能把“显式刷新成功”写成“自动刷新生命周期已完成”。

### 授权与显式刷新

| 条件/输入 | 可观察行为 | 状态/副作用 | 固定来源位置 |
| --- | --- | --- | --- |
| 登录，应用提供安装 UUID | 验证 UUID 格式，转为小写 `urn:uuid:`；生成 PKCE、state、nonce；先监听本地回调，再通知授权 URL 和手输提示 | 随机值属于本次操作；安装 UUID 的持久化由外部提供 | auth:226–280；pkce:21–33 |
| 缺失或非法 UUID | 返回明确安装 ID 错误；没有浏览器通知或 token 请求 | 无 callback server 资源 | auth:226–240 |
| 端口 1455 已占用 | 返回说明未完成登录或 Codex CLI 可能占端口的错误，不继续通知授权 URL | 没有成功创建的 callback owner | auth:240–249 |
| 正常登录 URL | `dynamic_agent_client`、应用名（默认 Pi）、host ID、固定 redirect/resource/scopes、S256/state/nonce | 每次登录重新动态注册；取得的 issued client ID 不是安装 UUID | auth:250–270 |
| HTTP callback 路径错误 | HTML 404；仍等待授权 | 不终止登录 | auth:97–100 |
| HTTP callback 有 error | HTML 400，授权 Promise 拒绝 | 进入清理 | auth:103–107 |
| HTTP callback 缺 code/state/client_id 或 state 错 | HTML 400；仍等待后续合法 callback/manual 输入 | **不终止登录**；与手输失败不同 | auth:53–61、111–120 |
| 手输 URL | 去外层空白；要求固定 origin 和 path；再检查 error/code/state/client ID | 非法手输会拒绝其 Promise，并可能成为 race 首个结果、终止登录 | auth:64–78、272–285 |
| callback 或手输先成功 | 发出交换进度通知；POST 表单包含 code/verifier/issued client ID/redirect/resource | 只取 Promise race 首个完成；成功后令牌交换也允许取消 | auth:183–205、282–286 |
| 首次交换成功 JSON | 要求非空 ID token、access、refresh、scope，正数且有限 expires_in，包含 direct scope | 返回新的 credential；expiry=`now + seconds*1000 - 180000`；保留 access/refresh 原字符串，scopes 按空白切开，不做去重 | auth:155–180、199–205 |
| 显式刷新 | 要求 stored client ID 非空；POST refresh_token/issued client ID/resource；同样验证 credential 字段 | 返回新 credential；不改写传入对象、不自行保存；刷新不要求 ID token | auth:208–223 |
| 显式刷新 HTTP/JSON/字段失败 | 抛错误，HTTP 错误包含状态和响应 body（不能视为安全日志格式） | 没有本模块落盘或回滚；服务器是否已旋转 refresh token 不可由这里确定 | auth:134–152、162–172 |
| 登录期间取消 | 依靠 prompt/HTTP 支持 AbortSignal；catch 若全局 signal 已 abort，统一为 `Login cancelled` | finally：先 abort 手输 prompt，后 close server，再 closeAllConnections | auth:277、286–298 |
| 转为模型请求凭据 | 返回 `{apiKey: access}` | 无 HTTP、无 refresh、无有效期检查 | auth:307–309 |

授权资源和交互边界：该文件并不直接打开浏览器，只通知 URL，由应用处理。回调监听 host 可被配置覆盖，但 redirect 始终是 `http://127.0.0.1:1455/auth/callback`。是否接受重定向后的重复 callback、环境覆盖的可部署性，以及平台 socket 差异需要明确的本地测试，不能凭抽象 Promise 替身声称解决。

### 请求与历史转换

| 条件/输入 | 标准化输出规则 | 来源 |
| --- | --- | --- |
| transcript 的 system 更新 | 默认将当前文本/section/tool 状态折叠为 leading system；启用 mid-conversation 支持才保持更新位置 | transcript:58–120；adapter:134–135 |
| system/developer 角色 | reasoning model 且允许 developer 时选 developer，否则 system；可明确不发送 initial system text | shared:214–230 |
| user 与 toolResult 图片 | 支持 image 时发送 data URL，工具 text 拼接换行；不支持时预处理为占位文本，连续图合并占位 | shared:81–108、232–260；transform:15–55 |
| 历史工具 Call 未配结果 | 在下一 assistant/user 或历史末尾前合成 `No result provided`、isError=true 的结果；跨 Call/Output 的 system 暂存到结果后 | transform:167–249；这是上游行为，生产真实性影响另审 |
| 历史 assistant 为 error/aborted | 整条跳过，不回放其部分内容 | transform:211–218 |
| 同 provider/API/model 的 reasoning signature | 从 JSON 字符串重建完整 reasoning item；无签名的 thinking 不产生 reasoning item | shared:269–274；transform:104–126 |
| 换模型/提供方 | redacted thinking 丢弃；可见 thinking 转 text，text signature 去除；工具 ID/配对结果跟随映射；不同 model 同 provider/API 不回放 item ID | transform:104–160；shared:163–195、299–311 |
| assistant 文本 | 保存原签名中的 id/phase；老签名纯字符串也接受；缺失自动生成 msg_pi；超长 id 用 shortHash 缩短 | shared:53–77、275–297；hash:2–12 |
| 工具调用回放 | 拆分 call_id 与 item id；普通 function/grammar custom 分别输出；namespace 仅相同 model 时回放；参数使用 JSON 字符串或 grammar 原文 | shared:299–333 |
| 工具声明 | 默认 function，strict 默认 false；compat 可抑制 strict 字段；constrained sampling 可选择严格 schema 或 grammar custom；tool search result 可添加 defer_loading | shared:360–398；constrained-sampling 是真实依赖 |
| 追加/移除/重定义工具 | addition-only 且 compat 支持时插入 additional_tools/tool_search；存在移除或重定义时回退当前完整工具集 | transcript:200–237；shared:197–212；adapter:302–324 |
| SIWC 判定 | 仅 provider=`openai`、baseUrl **精确**为官方 URL、apiKey 已提供且不以 `sk-` 开头；这是启发式，未验证 token 类型 | adapter:32–46 |
| 基础请求 | `store:false`、`stream:true`、完整 input，没有 previous_response_id；SIWC 略过 max_output_tokens/temperature/cache retention/cache options | adapter:325–349；既有 sign-in test |
| API key/其他 endpoint | compat 允许时 max_output_tokens 至少 16；temperature 和缓存字段按配置保留 | adapter:338–348 |
| reasoning 与额外选项 | 开启 reasoning 请求 encrypted_content；关闭时按 model off 映射；service tier/tool choice 仍可传；最后 samplingParams 覆盖命名字段，随后 onPayload 能再次改写整个请求 | adapter:350–388、159–166 |

ID/hash 等涉及 JavaScript UTF-16 code unit，而 Rust 默认按 UTF-8/Unicode scalar：跨语言必须使用明确 fixtures，不能把自然字符串长度/遍历直接当等价。JSON 字符串字段中的 key 顺序、转义、数值序列化会在 wire 上可见；外层 JSON object key 排序可忽略，但字符串内部不能不加说明地排序。

### 有序响应归约与终态

| 提供方事件/条件 | 对外事件与保留值 | 来源 |
| --- | --- | --- |
| 请求 HTTP 成功、进入 SDK stream | 顶层发 start；随后归约提供方事件；原提供方事件 hook 在每个事件处理前 awaited | adapter:189–195；shared:599–601 |
| output_item.added | 按到达顺序分配 contentIndex；reasoning/text/function/custom 建 slot 并发相应 start | shared:464–530 |
| delta 无对应 slot | 忽略该 delta，不补建 slot | shared:605–652 |
| text/refusal/thinking delta | 追加并发对应 delta；reasoning summary part.done 加两个换行 | shared:605–648 |
| function arguments delta/done | scratch JSON 持续累积，用 JSON repair/partial-json 尝试恢复；arguments.done 替换 scratch，并只在完整值以前缀包含已收片段时补剩余 delta | shared:649–670；json-parse:86–113 |
| custom input delta/done | 原文映射到声明输入 property，事件 delta 是构建 JSON 的片段而非裸输入；结束闭合 JSON，保留 namespace | shared:411–425、671–686、737–752 |
| item.done 无 added | 建 slot，故会产生 start 再 end；text/reasoning/function/custom 以 final item 修正最终内容 | shared:688–754 |
| item.done 正常收尾 | 保存 text id/phase signature、完整 reasoning signature、解析 tool arguments；去 scratch；发 end 并删除 slot | shared:693–754 |
| completed/incomplete | 标记看到 terminal；更新 response ID、usage/cost、rawStopReason；reasoning encrypted_content 仅补已完成且已保留 signature 的对应块 | shared:534–597 |
| usage | input 扣 cached/cache-write 且下限 0；reasoning/output/total 按服务字段；按模型价格并应用 service tier 倍率 | shared:561–583；adapter:391–420 |
| completed 且有 tools | stop 变 toolUse；工具尚有 scratch 表示缺 item.done，归约结束时报错，不能交付执行 | shared:594–596、777–790 |
| incomplete max_output_tokens | length；其他 incomplete（含 content_filter 或无 reason）=>error，并保留明确原因 | shared:794–823 |
| error/response.failed | 抛错误，不生成正常 done；顶层 catch 将部分结果包入 error 事件，并清除 scratch | shared:757–771；adapter:215–230 |
| 缺 terminal 即断流 | 归约结束报错，即使已有 text final_answer/item.done | shared:774–776 |
| terminal 中 queued/in_progress 或缺 status | 上游映射 stop；不是本轮可以默默收紧的规则 | shared:798–830 |
| 已取消，含成功之后取消 | 顶层在归约结束后重新检查 signal；最终为 aborted，发 error | adapter:201–203、221 |
| sharing quota 错误文本 | 顶层追加 ChatGPT usage URL；不自动切换 API 计费 | adapter:222–230 |
| 请求重试 | SDK maxRetries=0；外层默认 0，可由 options 启用；策略识别 HTTP/header、可取消 sleep；stream 已开始后的失败没有在此重新播放重试 | adapter:167–185；provider-retry:105–134 |

shared reducer 与顶层 stream 是两层语义：直接运行 reducer 的测试可能得到 stopReason=error 而不抛异常；顶层会将这个结果转为 error 事件。两种测试必须标明观察层级，不能把 reducer 的返回等同最终模型操作成功。

## 对抗场景与可共用 fixtures

JSON envelope 固定为 `{id, kind, input, environment, script, expected}`。当前类型包含 `convert`、`stream`、`request`、`refresh` 和 `authLogic`，login 本地 callback 测试单独执行。`authLogic` 的 operation 为 `hostId`、`callback`、`manual`、`credential`、`toAuth`，另增加依赖辅助行为 `successHtml`/`errorHtml`；从提取文件末尾导出的 4 个纯函数接缝取得基线，其函数体不变，修改前后哈希由 extraction manifest 记录。HTML 直接使用原辅助函数已存在的 export。`environment.nowMs` 注入时钟；script 按顺序给 provider events 或 HTTP 状态/body。expected 比较规范化 `{requests, events, result, error}`。本地 callback/server 测试观察 notifications、callback HTTP response 和真实 cleanup trace，不虚构 store writes。

| 组 | 正常场景 | 失败/边界反例 | 必须观察 |
| --- | --- | --- | --- |
| 授权 | 手输 URL 与本地 callback 各成功一次 | 缺 state、state 不同、缺 issued client、provider error、占端口、取消、手输先失败 | URL 参数、token form、notify 顺序、等待/失败差异、prompt/server 清理 |
| 显式刷新 | 新 access/refresh/expiry；无需 id_token | scopes 无 direct、空字段、坏 expires、短到已过期、missing client ID、HTTP失败/中止 | 请求表单、精确返回凭据或错误，原 credential 未改写，无落盘 |
| 历史 | text/tool/result/reasoning 同模型回放 | orphan tool 合成、error assistant 丢弃、跨模型 thinking 降级、长/特殊/Unicode ID | 请求 input 数组顺序、IDs/签名/namespace、string JSON |
| 请求策略 | OAuth 去禁用字段、API key 保留、grammar/strict tool | exact endpoint 末尾斜杠、empty token、sampling override、模型映射 off | 实际 SDK 发出 payload；不只观察 buildParams 中间对象 |
| 流 | text→function→toolUse，reasoning/backfill，usage | delta 提前、done无added、unfinished tool、无terminal、incomplete不同reason、provider error、取消 | 每次 emit 的即时 snapshot、final状态、error及scratch清理 |
| 流非规范输入 | 并行 output_index 交错 | duplicate added/done、相同 index 不同类型、unknown event、terminal后事件 | 保持原行为并登记；不假设服务端永远规范 |

运行证据要求：提取源码的静态事实只能标 `source-confirmed`；TS 单边执行标 `baseline-observed`；同 fixture TS/Rust 完整比较通过才能标 `equivalent-observed`。未测试矩阵项目保留 `not-exercised`。抽象 fetch 替身标 `transport-scripted`，本地真实 HTTP/SSE 才能标 `local-http-observed`，两者均不等于 OpenAI 实测。

首个 Rust auth 切片的当前证据：`cargo test --offline --test auth_equivalence` 初版 refresh 从未实现操作的 2 条预期失败变为 2 条通过；纯逻辑新增测试在未实现 `authLogic` 时独立失败，随后通过。最近一次成功的 3 条 Rust 测试逐项比较 12 个共享 refresh 和 22 个共享 authLogic fixtures 的完整 `{requests,events,result,error}`，refresh 也检查输入未改写；另一条独立断言检查短有效期（减去 180 秒后已过期仍接受）、令牌外层空白保留和 scope 重复。toAuth 缺 access 时输出省略 apiKey，显式 null 时保留，两个新增 TS/Rust 案例通过。HTML 4 个共同场景在未实现操作时先失败，移植原 MIT 页面模板与 escaping 后完整字符串通过，保留 LF、空 details 和特殊字符编码。此处是 `equivalent-observed / transport-scripted`，不包含自动刷新 owner或持久化。

真实 listener 切片另验证本地 1455 socket，token transport 仍是假 HTTP 回应：TS 9 个本地场景通过；Rust `cargo test --offline --test login_lifecycle -- --test-threads=1` 从未实现操作的 8 条预期失败开始，最终 11 条通过（9 个本地场景、1 个 clock 校验及 1 个 Rust target-only 外部 Future abort 场景）。场景包含正常/失败后端口可复用、坏 state HTTP400/坏 route404 后等待合法 callback、非法手输即失败、manual/HTTP access_denied、取消、缺 ID token、端口占用，以及浏览器式闲置 spare TCP 连接清理后第二次登录。额外检查 state/nonce 与 verifier 的随机来源、SHA256 PKCE 关系、issued client ID、URL/表单参数及 prompt abort→server close→closeAllConnections 的实际操作顺序。Rust 使用 ring 的安全随机数和 SHA256、base64 的 URL 无填充编码；SystemClock 由 fractional milliseconds 的失败断言修正为与 Date.now 一致的整数毫秒。

这些是同场景的 `local-http-observed` 证据，login 尚未接入 JSONL 整体事件逐条差分，不将独立测试概括为穷尽等价。Rust 回调 listener 只复现常规本地 HTTP 请求/响应和资源责任，不替代 Node 完整 HTTP parser、keep-alive、错误字符串及所有 socket 调度语义；token transport 承载网络和 JSON 解码，并未加入真正的 OpenAI HTTP 客户端。服务端已写 status 不保证客户端必定收到，测试不强求未被原实现保证的 flush 结果。原 credential-store 生命周期仍 excluded；OAuth 身份校验和注册缺口保持原样。

Responses 传输现增加单独的冻结 `fixtures/transport-scenarios.json`：8 个真实 loopback HTTP/SSE 场景在 Node 原 SDK/native fetch 与 Rust reqwest 0.13.4/raw SSE decoder 上通过。`cargo test --offline --test transport_equivalence` 先因未实现网络操作返回空请求和明确占位错误而失败，再实现真实网络并通过；另 3 个 decoder 测试从空 frame 的预期失败转为通过。场景为逐字节 UTF-8/emoji、CRLF 多 data 行、HTTP401、HTTP429 默认零重试、显式一次重试且 retry-after-ms=0、正常 HTTP EOF 但模型 terminal 缺失、请求前取消、stream 中 provider-event hook 触发真实取消。服务器捕获实际 POST body/header；只把网络地址改为 owned 127.0.0.1 随机端口，模型仍按 official endpoint 生成 SIWC 请求，归一化捕获地址为 original URL。没有用合成 Response 替代 HTTP、decoder 或请求 capture。

传输层只交付 raw SSE frame/HTTP failure；JSON 使用 typed UTF-16 `JsValue` 解码并交回既有 `ResponseSession`，逐事件更新同一 reducer，最终 finish/fail 仍由原行为映射负责。`[DONE]` 只是 SDK 流结束标记，不替代模型 terminal；取消后的 EOF 检查先保留缺 terminal/unfinished 错误，再标 aborted，避免把所有取消错误写成同一文本或额外发 done。SSE event:error 和 data.error 的 SDK 错误层与模型 provider event 层分开。

这 8 个是明确的 `equivalent-observed / local-http-observed` 有限边界；没有实际 TLS、远端 OpenAI、代理、redirect、HTTP/2 或完整厂商 SDK 验证。refresh 仍是脚本化 token transport，login token exchange 仍注入合成 HTTP 回应；真实回调 socket 不代表真实 OAuth 服务验证。

默认零重试由实际429场景核对。重试另采用原 `retryProviderRequest` 与替换 timer 的 8 个共同场景对照（`fixtures/retry-cases.json`）：指数退避的 `1-random*0.25` jitter、parseFloat 数字前缀、Infinity fallback、HTTP-date、最大等待期限与原 error.message、undefined status 的连接错误、x-should-retry=false、等待期间 AbortController 取消。纯 Rust retry 模块与原 helper 结果通过，网络层复用同一 retryable/delay_ms 策略，浮点 maxRetries 与 remaining 逐次减少一致；clock/random 可注入，真实默认用整数系统毫秒和安全随机 53-bit fraction。HTTP错误向策略传 cached SDK `APIError.makeMessage` 原始消息（例如 `429 message`），不提前替换为 Pi 已规范化的 provider 提示。主 Agent 还把真实429一次重试场景的等待改为61000ms：两边只产生一个实际请求，并同样返回 `Server requested 61s retry delay (max: 60s). 429 ...`；这是独立的实际 transport guard 复核，不由零等待测试推断。

上述对照之外的 TLS、网络拓扑与平台默认错误文字没有新增门禁承诺；也没有增加模型厂商、账号 owner、凭据存储或 CodebaseAgent 正式接入。本次只收敛固定独立模块和已抽离辅助语义，性能与结构优化保留为后续讨论。

最后的 Rust 投影修正有两项独立 red→green：`cargo test --offline --lib already_ready_callback_precedes_already_ready_manual_input` 暴露旧 unbiased select 选到 `manual-second`，改为 biased/callback-first 后 128 次已 ready 输入均选择 callback；独立 Node 命令也观察到 128 次 `Promise.race([Promise.resolve(callback),Promise.resolve(manual)])` 都返回 callback。`caller_aborting_login_future_closes_owned_listener_and_idle_connections` 先重现 caller abort Future 后 listener 仍占端口，加入模块资源 RAII 后实际端口重新绑定、idle TCP 收到 EOF/reset、prompt 与连接清理通过。connection owner 的 closed 状态与任务登记在同一锁下，避免 Drop 与新连接登记的竞态；只操作本模块持有的 task/socket，不按端口寻找或关闭别人的监听者。这是 **Rust target-only 生命周期适配**，不是对原 AbortSignal 取消行为的优化，也没有更改原 TS 源码或 G8 事实。

## 完全一致的验收定义与限制

本轮“完全一致”指**固定边界内，固定版本和共同场景下的可观察语义一致**，不指数学上已穷尽全部输入，也不指完整 SIWC 产品已完成。

1. 同一输入得到相同意义的 wire 请求；包括省略/null、参数字符串、工具类型、ID、签名和顺序。认证字符串不被误裁剪。
2. 同一事件序列产生相同事件种类、顺序、contentIndex、delta/结束值和发出当时的 partial 状态。
3. 最终内容、response ID、usage/cost、rawStopReason/stopReason、错误和 scratch 清理一致。不能只比较最终 text。
4. 授权的通知、HTTP/token 请求、credential、取消和 cleanup 一致。请求内已成功旋转但 app 尚未保存的问题不在本边界假装解决。
5. 非确定性只可规范化明确列出的 duration/随机输入；安装 ID/state/nonce/PKCE/expiry 若固定环境后仍可比，不得一律删掉。
6. 时间、JS UTF-16/hash、JSON 字符串和 partial parser 的行为差异必须有单独 fixture 或注明未覆盖。SDK envelope 默认/HTTP解析也有独立覆盖范围。
7. 差异的修复必须归类为 extraction bug、Rust port bug、许可的表示差异或 upstream defect；缺陷不能静默优化掉后再宣称一致。

事件 collector 必须在 push 时快照：上游 partial 共享一个可变 output。晚到队列消费或最后统一 JSON.stringify 会把多条历史事件显示成最终值；那只是对象别名现象，不能作为“事件在当时就是最终值”的证据。

## 上游缺口与未知，留在基线之外单独处理

| 编号 | 场景/证据 | 基线处理 | 正式使用前的后续 |
| --- | --- | --- | --- |
| G1 | 登录发送 nonce，但只检查 id_token 是非空字符串，不校验签名/issuer/audience/nonce | 忠实记录与测试；不把 presence 叫 OIDC 校验 | 以官方协议决定完整验证；不能把 Node 框架能力自动视为已有 |
| G2 | 每次 login 都使用 dynamic_agent_client，未持久化并重用 issued client ID | 基线保持每次新注册 | 生命周期设计再决定重连/撤销/连接身份 |
| G3 | SIWC 靠 endpoint/token前缀识别；samplingParams/onPayload可重引禁用字段 | 固定输入下对照原判断 | 生产明确 auth 类型并验证最终请求约束 |
| G4 | auth HTTP错误原样包含响应 body；并非安全的错误事实边界 | 使用纯假数据记录错误 | 生产脱敏、分类由已有工程契约控制 |
| G5 | 合成缺失工具结果、跳过失败 assistant | 原转换事实；不能据此修改真实 History | 与 CodebaseAgent Call/Output 真实性契约对接时单独决策 |
| G6 | 本文件 refresh 不持久化、不互斥，返回前验证响应 | 不把不存在的写入/锁加入等价基线 | store owner 需保证旋转令牌、并发、取消和落盘正确性 |
| G7 | token-shared 请求裸 function 是否被实际服务接受，以及动态工具策略 | 源码转换事实与协议接受性分开 | 官方规则/本地请求策略核对；真实账号实测另授权 |
| G8 | server 建立后，auth_url 的 notify 与 prompt 调用在 try/finally 之外；若宿主同步抛错，则不会执行该 finally | 普通 conforming interaction 场景与宿主违约场景分开；源码可推断泄漏风险，未运行验证 | 正式封装必须明确交互错误和资源清理边界；等价期不静默重写 |
| G9 | 原反例嵌入 arguments 字符串 `{"a":"\\uD800"}`：TS 保留 a 及孤立 surrogate，旧 Rust arguments 为 `{}`，三个 snapshot/最终结果位置有差异 | **已解决的移植差异**：原 observed-gap 记录保留；改用 typed `JsString` 的 UTF-16 code units 与 `JsValue`，输入、解析、状态和 JSONL 输出不再经 serde Value 丢弃孤立 surrogate | 保留原反例和扩展收敛用例，区别字符串内 JSON/string signatures 与普通外层对象；不是修改上游语义或把非法 surrogate 简单删掉 |
| U1 | identity/login、真实目录、服务额度、OpenAI错误分布、SDK在服务器异常时行为 | 未观察，明确未知 | 不从离线通过推导线上成熟 |
| U2 | callback/manual 同时 ready 的调度：JS 已 settled Promise.race 先注册 callback | 已有独立原语言观察与 Rust unit red→green，biased callback-first 已实现 | 仍不由这一平局场景推导所有跨 runtime 调度等价 |
| U3 | Rust 调用方直接 drop/abort login Future；JS 原文件只提供 AbortSignal取消输入 | target-only RAII 和真实端口/idle connection 回归已实现 | 原 TS G8 保持登记；Rust guard在unwind也释放资源，不吞 panic 或替原源码声称已修复 |

## Rust 投影与切片建议

独立Rust实现的使用接口、职责和接入缺口由[模块入口](../../../.scratch/siwc-port-lab/rust/README.md)维护。默认库只包含功能模块；原场景路由、假凭据/模型、脚本回调和模拟HTTP服务器置于可选fixtures。模块只返回登录/刷新凭据，保存、刷新触发与并发仍由调用方负责；本文件继续拥有原行为与上游缺口，不因结构整理改写原协议事实。

先冻结以上事实及 fixtures，不重新设计 Agent。内部可用惯用 Rust 表达，只要保留边界语义。

| 顺序 | 切片 | 独立成功标准 |
| --- | --- | --- |
| 1 | 请求/历史转换与显式 refresh | 共享 fixtures 对照请求字段、ID/hash/Unicode、token form和credential；无需模型或账号 |
| 2 | 流 reducer | 同一 provider events 输入逐次 snapshot 对照；completed/incomplete/error/unfinished/交错场景通过 |
| 3 | 顶层 request + 本地 HTTP/SSE | 核对真正的 serializing transport、start/done/error层、HTTP失败/断流/中止；SDK与函数替身差异有记录 |
| 4 | 登录本地资源生命周期 | 用合成 callback/code 和 token server 验证 race、非法回调继续等待、手输失败、取消、端口清理；不打开真实授权 |
| 5 | 缺口修复与工程集成设计 | 单独变更规格和版本；凭据 owner/ID token/namespace/安全日志/History真实性不随本实验自动批准 |

全范围移植如未完成，应公布已覆盖的 kind、fixture 数和 remaining 分支；禁止用“Rust全部一致”概括只有 refresh/基础text路径的实验。
