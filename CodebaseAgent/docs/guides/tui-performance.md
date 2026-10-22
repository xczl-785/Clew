# 超大历史恢复与 TUI 性能基准

本指南用于离线复跑实际恢复、显示投影与绘制路径，判断历史规模增长影响哪些操作。命令在 CodebaseAgent 工程目录执行，不读取真实会话、凭据或调用模型，不安装程序。

```powershell
cargo test --release --offline --bin codebase-agent tui::performance_tests::large_history_tui_benchmark -- --ignored --exact --nocapture
cargo test --release --offline --test history_display_scale large_history_recovery_benchmark -- --ignored --exact --nocapture
```

使用release构建，分别执行，避免编译、其他基准或高CPU任务干扰计时。输出中的JSON行可以保存用于版本间比较；比较时保持机器、构建模式、数据生成器和窗口尺寸一致。计时报告不是跨机器通用门禁，不把一次低延迟当成性能保证。这两项默认忽略，日常`cargo test`不承担性能测量。

## 测量内容

TUI样本含500、5,000、10,000个成功回合，混合中文、英文、emoji、组合字符、Markdown及Rust代码块。每10回合有一组过程文字和已完成工具，每1,000回合切分Session及显示checkpoint；工具详情沿用默认折叠。数据先构造为RestoredSessionView，再经过真实TuiState和rendering路径，不以字符串拼接代替绘制。

| operation | 测量范围 | 样本数 |
| --- | --- | --- |
| restored_view_projection | 已恢复事实到TuiState的投影 | 1 |
| cold_draw | 120×40首次布局及TestBackend绘制 | 1 |
| steady_draw | 相同窗口和内容的重复绘制 | 30 |
| scroll_draw | 回到顶部并向下移动，再绘制 | 30 |
| append_draw | 在末尾逐条追加用户消息后绘制 | 8 |
| width_reflow | 宽度80、160、120重排，高度40 | 3 |

测试检查真实尾部标记出现在可见字符网格中，避免仅生成历史而未绘制末尾的伪基准。p50取排序中位附近样本，p95取向上取整分位；小样本的p95通常等于最大值，不能据此推断总体分布。

恢复样本从真实Agent生成的单回合JSONL模板展开，修改合法的sequence和Turn身份，避免样本准备阶段执行上万次sync。文件约0.9、9、18MB，分别5次执行`JsonlThreadStore::open`及`display_history`，验证用户消息数量和模型History数量。样本生成不计时，文件缓存通常已热；这不是冷盘启动、含工具/多Session/checkpoint的恢复性能证明。原有500回合、多Session和checkpoint正确性回归仍独立保留。

## 结果的适用边界

TestBackend包含布局、样式和字符网格绘制，不包含真实终端传输/刷新延迟、输入硬件延迟和Provider耗时。未测进程峰值内存、全部工具详情展开、超长单条流式回答、极大会话目录或损坏文件恢复。调整这些路径时应增加对应场景，不从当前样本外推。

测到追加或重排随历史规模明显增长时，先检查缓存失效及布局复制，再决定是否引入增量布局或可见区按需布局。对照来源和本次机器测量见[交付与基准记录](../archive/2026-10-22-titles-and-tui-performance.md)；后续优化范围由STATUS管理。
