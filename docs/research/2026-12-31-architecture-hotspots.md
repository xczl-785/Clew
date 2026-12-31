# 架构热点：目标平台复测

本轮任务按 A03 → A02 → A08 复测，实测后才决定是否改变生产路径。旧 M4 数字和源码风险不能代替 Windows 结论。当前 Windows 设备未连接，以下是已准备的离线入口，不代表 Windows 已通过；母项继续保留。

## 同口径执行

在目标机器的隔离工作树、无其它编译/基准争用时使用 release。夹具不读取个人会话或配置，不调用真实模型、外网和外部写工具；stdio 探针仅使用合成回环 HTTP 提供方。A03 用临时目录的实际文件系统同步；Windows 可将本次进程的 TEMP/TMP 指向选定磁盘的隔离临时目录，运行后还原。记录 OS、CPU、磁盘、构建提交及实际输出，不能混用不同平台计算提升比例。

```powershell
cargo test --release --locked --test app_server_stdio a03_stdio_durable_stop_latency_benchmark -- --ignored --exact --nocapture
cargo test --release --locked --test architecture_hotspots a03_durable_commit_cancellation_benchmark -- --ignored --exact --nocapture
cargo test --release --locked --test architecture_hotspots a02_output_commit_allocation_benchmark -- --ignored --exact --nocapture
cargo test --release --locked --bin clew application_host::content_channel::performance_tests::a08_paused_observer_benchmark -- --ignored --exact --nocapture
```

- **A03**：真实 Agent、JSONL `sync_data`、256 个串行候选结果；独立 OS 线程在第一项工具开始后发取消。统计信号至核心终态延迟，并冷开验证取消关闭与所有调用结果。核心探针不冒称 UI/stdio 的 Stop ACK；补充 stdio 探针由独立客户端观察本夹具JSONL首条Output写入后立即发 `Interrupt`（同时断言尚未写完256项），不以可能被主循环积压延迟的 `ToolStarted` 接收时间代替真实写入期，分别统计发送至接纳、至终态和同时 `Ping` 的耗时，使用真实 JSONL 同步与256项只读工具，仍不包括 UI 渲染时延。剩余数百项的执行和逐项耐久收口时间均可能在口径内，不能从总时延中扣除。
- **A02**：64/512/2,048 个普通旧回合，加一条128 KiB/1 MiB/4 MiB的历史大工具结果，目标批 4/4/16 项。只在真实 `ToolStarted` 至 `OutputRecorded` 间计时和统计分配，串行无持久化，排除模型采样及磁盘。仅统计采样线程请求分配字节/次数，不是所有线程分配、RSS 或峰值存活内存；全局计数分配器仅在此独立测试可执行文件中存在，不进入产品。
- **A08**：真实观察 channel 暂停消费250ms，1,000/10,000条4KiB文本的可靠事实按序恢复；期间每次更新预览，最终仅一个最新快照。队列长度为真实缓冲量，文本字节为载荷下界而非进程内存。种子事件来自真实Agent，其后为合成压力回放，不冒称端到端Transport实测。外层Transport及消费者断连后持久结果仍需既有回归配合。

这些是手动性能探针，默认测试忽略；不设易受机器波动影响的时间门槛，不修改提交顺序、超时、队列上限或持久化格式。

## 本项保留的限制与边界

本轮尚未改变生产路径。历史候选先校验、耐久提交后安装，提交失败仍 fail-stop；取消不撤销已开始或已提交的事实。可靠观察事实仍是按序队列，没有新增数量/字节截断；答案与进程预览维持各一个可替换槽和既有约33ms刷新节奏。外层 stdio 继续沿用12项事件窗口及4秒卡住写管道的监督期限，该期限不是刷盘超时，不用它裁决普通慢盘。持续不消费时内层可靠事实仍可能增长，这是待Windows压力实测的余项，不以短暂停顿排空推定长期有界。

本页手动夹具的规模、250ms暂停、60秒死等保护等只限定测试，不修改任何产品队列、历史或正常交互能力。A04/A09不在此轮单独拆分。

## Mac 探针自验（不能代替 Windows）

2026-12-31，基线 `f1c24e2f`，macOS 26.5.2 / Apple M4 / arm64 / release / USB SSD APFS；隔离配置、JSONL与假回环模型，无付费调用。四个手动探针全部运行通过。尚未做生产优化，也没有优化前后对比。

| 探针 | 实测 | 能说明什么 |
| --- | --- | --- |
| A03 真实 stdio，5次256项批次 | 第一条Output可见、尚余255条时发Stop；接纳中位1283ms（1061–1507ms），终态中位1312ms（1086–1523ms），并发Ping中位1283ms。全部256项都有结果。 | 高压同步写入下该Mac默认控制面确有约1秒接纳阻滞；不是只用同任务轮询模拟出的结论。仍需Windows同口径实测。 |
| A03 核心取消，8次 | 独立线程直接取消到终态中位1036ms；冷开全部256项及取消收口均恢复。 | 直接信号不等于立即完成；未开始调用的显式结果仍需耐久收口。不是stdio ACK。 |
| A02 64/512/2048旧回合 | 单Output中位约0.044/0.111/0.291ms；最大样本16项累计请求分配161,765,424字节。 | 复制仍产生可观分配；不是峰值RSS，不能与旧夹具的不同边界直接计算提速。 |
| A08 暂停250ms | 1,000/10,000条可靠事实，文本载荷下界4,105,000/41,050,000字节；预览1槽，恢复后全部顺序排空，断连明确返回观察失败。 | 内层仍会积压；不证明长期有界或端到端传输字节峰值。 |

首轮stdio探针在**收到**ToolStarted后才触发Stop，得出约0.04–0.09ms接纳，但观察本身会被阻塞主循环延迟，收到时整批可能已写完；此组数据已判无效，不作为性能结论。最终探针在模型返回前先确认已启动回合，再由独立客户端只读监测隔离JSONL，并同时发送Interrupt/Ping与消费终态，避免将通知延迟藏到计时之外。

Windows上线后按同一顺序复测，并补充多工具历史的压力形态，再决定A03/A02/A08的最小优化；当前不能宣布该母项解决，也不能据Mac通过断言Windows正常。
