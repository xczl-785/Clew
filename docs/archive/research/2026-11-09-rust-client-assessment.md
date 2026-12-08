# Rust 客户端复用评估（2026-11-09）

本文为[渐进计划](../plans/model-provider-expansion-plan.md)的 P0 决策提供源码证据；只评估，不表示已决定迁移或已通过运行验收。证据为 crates.io 发布包及其 `.cargo_vcs_info.json` 指向的上游 commit；未编译 SDK，未发送模型请求，未修改生产依赖。

## 判断

两库均可复用，但不能直接用默认的高层返回对象替代 CBA 的完整 Responses 协议与持久历史责任。**async-openai 的 BYOT JSON 流是可行的底层候选**，可以把每个 `Value` 重新交给现有 `responses_protocol::Session`，保留 done 与 completed 的全部字段；不是因为默认类型有损就必须排除整个库。**genai 0.7.3 的 raw_frame_sink 也是可行的观察入口**，但把旁路回调变成唯一权威协议输入需要额外胶水，并且仍经过其请求编码与标准化流的生命周期，收益没有 BYOT 路径直接。

建议 P0/P1 先沿用现有 reqwest + SSE + 严格 Session，完成实际厂商差异；不把换客户端设为 DeepSeek/MiMo/Go 的前置条件。如确实希望减少 SSE 维护，再单独做 async-openai BYOT 的本地夹具验证后决定替换。该建议来自净收益与迁移面判断，不是认为 Rust 客户端不支持 Responses。

## 固定版本与证据定位

| 对象 | 版本 | 发布包记录的 commit | 许可证 / MSRV / HTTP |
| --- | --- | --- | --- |
| async-openai | 0.43.0，本次 crates.io newest | `e4daebb3ef3f4b89df9fbab5fb319bff077dcfce` | MIT；manifest 声明 Rust 1.75；reqwest 0.13、default-features=false，开启 json/stream/multipart/query；默认 rustls |
| rust-genai（CBA 当前 Cargo.lock） | 0.6.5 | `660b752fa62b639311e9c89642cbd9ce90565eb7` | MIT OR Apache-2.0；edition 2024、未声明 rust-version；reqwest 0.13，json/stream/gzip/charset/http2/system-proxy，default-features=false；默认 rustls-tls |
| rust-genai（本次 crates.io newest） | 0.7.3 | `b44951653cda95fc80a53e9d68c7eb3a6d43e502` | 同许可证、edition 2024、未声明 rust-version；reqwest 0.13；system-proxy 改为 crate feature 且默认开启 |

“未声明 rust-version”不等于没有最低要求；edition 2024 自身要求支持该 edition 的工具链，实际传递依赖 MSRV 未做构建验证。async-openai 的 1.75 也只是该包 manifest 声明，不能代替完整依赖图在该工具链上的可构建证明。三者均与当前 CBA 的 reqwest 0.13 主版本对齐；Cargo feature 合并与实际锁定版本仍需采用时检查。

来源：[async-openai manifest](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/Cargo.toml)、[genai 0.6.5 manifest](https://github.com/jeremychone/rust-genai/blob/660b752fa62b639311e9c89642cbd9ce90565eb7/Cargo.toml)、[genai 0.7.3 manifest](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/Cargo.toml)。原始发布包本地缓存位于已忽略的 `.scratch/sdk-assessment/`，不作为生产依赖。

## 支持矩阵

“支持”表示已从所列版本源码追踪到入口与处理路径，不等于完成运行验收。“不支持”限定指定路径，不扩张为整个库不可用。

| CBA 所需行为 | async-openai 0.43.0 | genai 0.6.5 | genai 0.7.3 |
| --- | --- | --- | --- |
| Chat / Responses 请求和流 | 支持两者；OpenAI API 资源，不内建全部第三方能力规则 | 支持两者及厂商适配 | 支持两者及更多厂商适配 |
| JSON 自定义请求、vendor extra | 支持 BYOT Serialize/DeserializeOwned；可用 Value，不必改上游类型 | 支持 extra_body 合并；仍经过 adapter 生成基础请求 | 同左 |
| 未知 JSON 字段/事件完整交应用 | `BYOT<Value>` 支持；普通强类型路径不保证保留未知字段，未知 event type 可反序列化失败 | 普通 Responses 流不支持：Unknown 跳过；无 raw_frame_sink | raw_frame_sink 支持事件名与 JSON/text；普通流仍跳过 Unknown |
| reasoning content 与 summary 区分 | BYOT 完整保留；普通类型也有相应字段/事件，但不是 CBA 校验器 | 普通流合为 reasoning_content，无法恢复原始 item | 普通流仍合并；raw sink 可自行区分 |
| done 密文、完整 item 与终态权威校验 | BYOT 能保留数据，权威与一致性仍由 CBA Session 判断 | 只收集密文字符串和标准化结果，不保留完整事实 | done 密文优先、completed 作 fallback，但仍只收集字符串；raw sink + CBA 可保留完整事实 |
| EOF 未 completed 必须失败 | 库仅结束流；需继续调用 CBA Session.finish | 高层可从 EOF 生成 End，不符合 CBA 要求 | 同左，需旁路校验 |
| HTTP client 注入、代理/TLS、超时 | 支持 with_http_client/build；禁重试还需无重试 service | 支持 with_reqwest；可传宿主已配客户端 | 同左，另有 stream header/read timeout |
| 全部应用级自动重试关闭 | 默认不符合：内建 3 次重试；middleware + plain ReqwestService 可去掉该层 | 检查的直接 send/流路径无应用重试循环 | 同左；两者均仍需宿主配置 reqwest 自身 retry 策略 |
| 取消 | drop 返回流可结束后台任务并释放 response；需宿主控制 future/stream，未验证远端停止计费 | 持有 future/response 的普通流，drop 路径可释放；未执行取消试验 | 同左 |
| 冻结认证、端点 | 显式 Config 可以；避免默认环境值，冻结全部字段；Config trait 可表达不带认证 | 显式 AuthData::from_single/ServiceTarget；避免 from_env 与每次动态 resolver | 同左 |
| 请求/会话 headers | Config headers + API request options；会话身份由 CBA 持有 | ChatOptions.extra_headers 与客户端默认配置 | 同左 |
| 模型目录 | /models list + BYOT 可保留扩展；不是厂商能力目录 | all_model_names 多数为静态清单，不能代替 CBA 目录 | 同左；调用分发现在传入宿主 web_client，仍需逐 adapter 核实 |
| 完整替代 CBA Agent/历史/协议责任 | 不支持，也不应承担 | 不支持，也不应承担 | 不支持，也不应承担 |

## async-openai 的实际可用边界

[Responses create_stream](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/responses/responses_.rs#L45)使用 BYOT 宏提供泛型请求和输出；底层 [client.rs:769–887](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/client.rs#L769)将每个 SSE `event.data` 反序列化为输出类型。因此选 Value 可保留任意 JSON 的字段、reasoning content/summary/encrypted_content、output_item.done 以及 completed.output，不需要等待 SDK 类型更新。BYOT 请求应明确携带 stream:true，不能依赖普通类型入口替请求补该字段。

通用流没有暴露 SSE event 名/id/retry，跳过 keepalive 并把 [DONE] 当结束符。**这本身不是淘汰理由**：CBA 当前 [SseDecoder](../../../src/model/chat_wire.rs)也只提取 data，Responses 协议实际以 JSON 的 type 分发。采用前应固定“需要保留 JSON，不需要保留原始 wire 字节”的边界。Value 解析后再序列化交 Session 在结构语义上可行，但精确原文、数值边界与解析错误分类需夹具验证。

[typed ResponseStreamEvent](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/types/responses/stream.rs#L8)包含 reasoning summary/text、output_item.done 等，并不做 CBA 所需的整流一致性验证。默认强类型反序列化不是未知字段保存机制。不能把它当作完整 replay 状态。

[默认执行器](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/executor.rs#L138)即使通过 with_http_client 注入也会包 OpenAIRetryLayer；[默认次数为 3](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/middleware/retry/openai.rs#L52)。可开启 middleware，通过 `with_http_service(ReqwestService::new(host_client))` 注入单次执行，避免默认重试；这个 service 已由库公开，无须自写 Tower 实现。[plain service](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/executor.rs#L104)仅 build + client.execute。HTTP 客户端还需由 CBA 配置其自身 retry 策略；不能把“无SDK重试”等同“网络层绝不重试”。SSE 使用单次 bytes_stream，没有 EventSource 自动重连循环。

流内部为后台任务 + unbounded_channel；[接收方关闭分支](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/client.rs#L835)能中止空闲上游读取。这是明确的 drop 支持，但与当前随消费读取的背压模式不同；高吞吐/慢 observer 的内存行为需本地验证。库返回的原始错误可能含服务响应，仍需经过 CBA 的诊断脱敏/错误分类，不能直接显示。

[Config](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/config.rs#L14)支持自定义 headers/url；默认 OpenAIConfig 会捕获环境值，应显式构造冻结字段或实现 CBA Config，避免读取无关环境组织/项目值。SDK固定资源后缀 /responses、/chat/completions、/models，当前完整生成URL不能简单当 api_base 传入，需要拆 base/path，任意完整端点语义是采用时的适配点。[Models::list](https://github.com/64bit/async-openai/blob/e4daebb3ef3f4b89df9fbab5fb319bff077dcfce/async-openai/src/model.rs#L24)可复用请求，不决定厂商模型能力。

## genai 新旧版本的边界

0.6.5 已有 Responses、reqwest 注入、extra_body/extra_headers，因此当前没有使用 genai Client 并非因为它完全没有协议支持。但其标准化结果不是 CBA 的全部事实。

0.7.3 的 [OpenAIRespStreamer](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/adapter/adapters/openai_resp/streamer.rs#L27)仍将 reasoning_text.delta 与 reasoning_summary_text.delta 归一为同一 ReasoningChunk；未知事件被跳过，解析错误会记录并跳过；EOF 分支可以生成正常 End。output_item.done 密文优先、completed fallback 的改善确实存在，但不是完整 item/ID/summary/content 的权威一致性校验。

其[历史编码](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/adapter/adapters/openai_resp/adapter_impl.rs#L558)从 ThoughtSignature 重建 `{type:reasoning,encrypted_content,summary:[]}`，不保留原完整 reasoning item。CBA 已有精确状态不能先转这种标准化消息再假定无损恢复。启用 reasoning capture 还会[主动添加 summary:detailed 及 include:reasoning.encrypted_content](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/adapter/adapters/openai_resp/adapter_impl.rs#L179)，DeepSeek 等服务仍要控制/覆盖请求；extra_body 的对象 merge 不等于任意移除字段功能。

0.7.3 的 [raw_frame_sink](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/chat/frame_sink.rs#L24)可访问事件名和 JSON/text，确实解决普通流未知信息不可见的问题。[EventSourceStream](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/webc/event_source_stream.rs#L69)先 tap 再标准化，能把原始 JSON 交 CBA Session。但 sink 是无返回值同步回调，不是一个可直接传播协议失败的 async Stream；必须保存独立状态、把错误传回消费循环、确保取消释放与终态验证，避免库先合成 End 被当成功。它提供 decoded data，不是完整 wire 原文；SSE line trim 等归一化也需夹具核对。

[ClientBuilder::with_reqwest](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/client/builder.rs#L25)与 [直接单次 send](https://github.com/jeremychone/rust-genai/blob/b44951653cda95fc80a53e9d68c7eb3a6d43e502/src/webc/web_stream.rs#L234)可以沿用宿主HTTP策略。认证/端点必须显式固定，避免模型名自动推断或环境resolver改变已确定协议。新增 OpenCodeGo adapter 的名字仅证明存在实现入口，不证明其默认协议、会话headers与CBA需求一致。

## 可删除什么，仍要补什么

| 方案 | 可被替换/删除的现有责任 | 仍保留或新增的胶水 | 迁移成本与净收益 |
| --- | --- | --- | --- |
| 现有HTTP/SSE继续使用 | 无迁移删除；直接针对实际厂商补少量请求/事实差异 | 已有请求编码、Session、history、诊断及Agent控制面 | 最低；当前任务的基线推荐 |
| async-openai `BYOT<Value>` | 选中入口的 POST/JSON发送、SSE framing、分块UTF-8；全部Chat/Responses消费者迁移后才可删共享 SseDecoder | 薄Config与固定base/path、无重试service装配、Value→Session桥、错误/timeout/observer/取消边界；保留请求厂商字段、严格Session和完整历史 | 中；SSE维护可实质减少，但HTTP发送本身仅几十行，错误分类不能一起删；增加依赖和后台无界缓冲语义 |
| async-openai普通强类型 | 可复用 OpenAI 请求结构/事件类型 | 每遇厂商额外字段要类型扩展/BYOT；完整事实仍需原JSON | 不宜作为本批统一默认路径；收益不及直接BYOT |
| genai0.7.3普通Chat API | 厂商请求编码与普通流标准化 | 对严格native history仍需原始状态通道、厂商参数限制和协议校验 | 当前直接替换不符合CBA事实要求 |
| genai0.7.3 raw sink | 其支持的入口可接管HTTP/SSE | 回调桥接、错误锁存、额外状态/取消；完整 input item 要绕过普通历史编码或进一步适配；必须制止不支持的默认字段 | 中到高；为仅HTTP/SSE复用引入的双通道复杂度偏大，跨原生协议未来再评估 |

`src/model/sdk_stream.rs::request_body`、`responses.rs::request_body/configured_request_body` 的厂商参数与历史投影不会因为引库消失。`responses.rs::read_stream_with_scope`可将网络读取部分换成Value流，但仍需Session.push/finish及最终ModelSample投影。`chat_wire.rs`的 StreamTurn校验、usage差异处理也不由SSE库代替。SIWC认证/会话、主方/子方/压缩/reviewer、权限审批、Call/Output、历史scope及持久化均不移交客户端。

## 采用前的最小验证

这部分是建议验证，不是本轮已执行：在临时独立 harness 或现有测试入口中，用本地HTTP夹具验证 `BYOT<Value>` 全字段往返与现有 Session 的同一结果；覆盖 done/completed 密文不同、summary/content 并存、未知字段、非法JSON、EOF未完成、400/429/500单次请求计数、慢observer、空闲流取消、header/auth/baseURL及代理设置。保留现有失败脱敏断言。若这些通过且能真正删除共享SSE维护，才值得实施替换。

本轮完成源码静态评估和报告，不宣称第三方端点可运行、最新库可以无改动编译、代理/TLS/取消实测通过，也不承诺具体工期。当前证据已足够决定不把客户端迁移强绑到第一批Responses接入；剩余不确定性用上述有限夹具验证比继续比较README更有效。
