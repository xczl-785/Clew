# 上下文计量、摘要质量与历史规模验证快照

日期：2026-09-21。生命周期：`closed / traceback-only`。

本快照记录实践 0003 扩展项的截止证据，事实来源是当次 Provider 探针和离线规模测试；后续仅供计量、摘要或历史规模问题复验时追溯。探针和测试完成时本次记录关闭，结果已进入当前能力与状态文档；后续运行产生的新证据应写入相应当前事实来源，不续写本快照。当前状态仍以 [STATUS](../STATUS.md) 为准。

## Provider token 校准

运行 `cargo run --example deepseek_token_calibration`，使用当前配置的 `deepseek-v4-flash`，比较 DeepSeek adapter 在请求前的估算与 Provider 响应返回的 input usage：

| 样本 | adapter 估算 | Provider usage | 有符号误差 |
| --- | ---: | ---: | ---: |
| 英文长文本 | 1843 | 907 | +103.197% |
| 中文长文本 | 1768 | 1625 | +8.800% |
| 混合历史与工具 schema | 1832 | 1300 | +40.923% |

三例 MAPE 为 50.973%，最大绝对误差为 103.197%。结论不是用三个样本拟合新的魔法系数，而是：当前估算明显偏保守，适合在首次 usage 到达前充当安全门禁，但不能宣称是精确 tokenizer；首次真实响应以后，Harness 的 hybrid 计量继续以 Provider usage 为锚点。

DeepSeek 官方说明 token 比例仅是估算，API 返回 usage 才是实际用量；官方 recipe 同时要求 tokenizer 与具体模型版本、prompt encoding 匹配。因此当前不接入一个无法证明与 `deepseek-v4-flash` 服务端 chat template 同构的本地 tokenizer，避免“更精细但错误”的公共事实。

- https://api-docs.deepseek.com/quick_start/token_usage/
- https://github.com/deepseek-ai/deepseek-recipe/blob/main/docs/tokenizer.md

## 真实摘要质量探针

运行 `cargo run --example deepseek_compaction_quality`。探针只发送虚构的火星温室任务，不包含仓库、实现或真实会话数据。摘要完整保留六类带稳定标记的事实：目标、决策、证据、待办、不确定性和失败信息；结果为 6/6，摘要 1849 bytes。

该结果只支持“当前模型与 prompt 在这个代表性样本上保真”，不证明所有长历史都不会遗漏。可执行探针被保留，便于更换模型或压缩 prompt 后复验。

## 大历史恢复

`tests/history_display_scale.rs` 构造 500 个完整 Turn、5 个 Session 和 5 个 checkpoint。恢复后展示时间线仍包含 500 条用户消息、500 条助手消息及全部 checkpoint；模型可见 History 只包含最后一个 checkpoint 摘要。该测试不设脆弱的墙钟耗时阈值，本机测试耗时约 0.88 秒，仅作为观察值。

## 复验命令

```powershell
cargo run --example deepseek_token_calibration
cargo run --example deepseek_compaction_quality
cargo test --test history_display_scale
```

前两项会调用外部 Provider，需要本地 `.env.local` 中存在有效凭据；第三项完全离线。
