# 超大历史恢复与 TUI 性能基准

本指南用于离线复跑实际恢复、显示投影与绘制路径，判断历史规模增长影响哪些操作。命令在 Clew 工程目录执行，不读取真实会话、凭据或调用模型，不安装程序。

```powershell
cargo test --release --offline --bin clew tui::performance_tests::large_history_tui_benchmark -- --ignored --exact --nocapture
cargo test --release --offline --test history_display_scale large_history_recovery_benchmark -- --ignored --exact --nocapture
```

使用release构建，分别执行，避免编译、其他基准或高CPU任务干扰计时。输出中的JSON行可以保存用于版本间比较；比较时保持机器、构建模式、数据生成器和窗口尺寸一致。计时报告不是跨机器通用门禁，不把一次低延迟当成性能保证。这两项默认忽略，日常`cargo test`不承担性能测量。

## 测量内容

TUI样本含10、200、500、5,000、10,000个成功回合，混合中文、英文、emoji、组合字符、Markdown及Rust代码块。每10回合有一组过程文字和已完成工具，每1,000回合切分Session及显示checkpoint；工具详情沿用默认折叠。数据先构造为RestoredSessionView，再经过真实TuiState和rendering路径，不以字符串拼接代替绘制。

| operation | 测量范围 | 样本数 |
| --- | --- | --- |
| restored_view_projection | 已恢复事实到TuiState的投影 | 1 |
| cold_draw | 120×40首次布局及TestBackend绘制 | 1 |
| steady_draw | 相同窗口和内容的重复绘制 | 30 |
| scroll_draw | 回到顶部并向下移动，再绘制 | 30 |
| append_draw | 在末尾逐条追加用户消息后绘制 | 8 |
| stream_tail_draw | 同一末尾预览逐次增大正文，再走真实绘制 | 30 |
| width_reflow | 宽度80、160、120重排，高度40 | 3 |

测试检查真实尾部标记出现在可见字符网格中，避免仅生成历史而未绘制末尾的伪基准。p50取排序中位附近样本，p95取向上取整分位；小样本的p95通常等于最大值，不能据此推断总体分布。

恢复样本从真实Agent生成的单回合JSONL模板展开，修改合法的sequence和Turn身份，避免样本准备阶段执行上万次sync。文件约0.9、9、18MB，分别5次执行`JsonlThreadStore::open`及`display_history`，验证用户消息数量和模型History数量。样本生成不计时，文件缓存通常已热；这不是冷盘启动、含工具/多Session/checkpoint的恢复性能证明。原有500回合、多Session和checkpoint正确性回归仍独立保留。

## 结果的适用边界

TestBackend包含布局、样式和字符网格绘制，不包含真实终端传输/刷新延迟、输入硬件延迟和Provider耗时。下节单列整套基准进程峰值RSS；它不代表真实终端会话的常驻内存。未测全部工具详情展开、超长单条流式回答、极大会话目录或损坏文件恢复。调整这些路径时应增加对应场景，不从当前样本外推。

测到追加或重排随历史规模明显增长时，先检查缓存失效及布局复制，再决定是否引入增量布局或可见区按需布局。当前消息缓存只持有身份、版本与行区间，扁平行是布局的唯一持有者；同宽更新保留前缀并移动未变后缀，不为每条消息再深复制一份正文、样式和复制映射。CopyDocument继续从首个变化消息边界增量重建，不重建不变前缀。本次同设备结果见下节；旧交付记录仅作对应版本的历史基线。不同设备或生成器的数值不可直接计算优化比例。

## 增量缓存正确性回归

```powershell
cargo test --release --locked --offline --bin clew tui:: -- --test-threads=1
cargo test --release --locked --offline --bin clew tui::performance_tests::selection_large_history_benchmark -- --ignored --exact --nocapture
```

`layout_cache_tests`对每次增量更新与强制完整重排比较字符网格、源位置、复制全文/命中坐标、动画几何与阅读锚点，另检查未变前缀不重新分配。操作涵盖末尾预览、历史中段更新/插入/删除、不可见组、表格、空文本、宽度变化及选择快照释放；它不把速度门限写成易受机器负载影响的单元测试断言。


## 大规模等价与跨屏复制

以下是显式启动的正确性回归，不把昂贵的全历史对照加入日常测试，也不拿它的耗时当绘制基准：

```powershell
cargo test --release --locked --offline --bin clew tui::performance_tests::large_history_layout_equivalence -- --ignored --exact --nocapture
cargo test --release --locked --offline --bin clew tui::selection::tests::large_history_cross_screen_selection_copies_entire_history -- --ignored --exact --nocapture
```

前者复用上述恢复样本，对冷首绘、首/中/尾滚动、追加、流式更新、80/160/120改宽、工具详情展开/折叠逐次强制全量重排，比较所有行的正文、样式、源位置、表格复制分组、复制全文/坐标、动画几何及阅读锚点，并核对实际可见字符网格。后者在500、5,000、10,000回合从顶部视口的首个可选行鼠标按下，滚至最后一行跨屏拖选，再在三种宽度重新生成复制请求，核对整段载荷；不会真实写入系统剪贴板。常规 `selection_tests` 继续覆盖冻结流式更新、拖选自动滚动、双击/三击、点击展开与剪贴板回执。

本次没有历史数量/复制长度新上限，没有虚拟化或延迟显示不可见历史；冷首绘、改宽和选择快照仍随完整历史规模增长。峰值内存需按实测进程单列，不能将布局单份持有误报为整个进程内存减半。


## 2026-12-31 同机对照

基线是 `f1c24e2f` 的生产代码，仅给既有基准增加10/200回合；该版本已经增量更新扁平行与CopyDocument，历史记录的“追加138ms/全量重建”不再描述当前主线，不能据此计算本轮提速。本轮只去掉每条消息对行正文、样式、复制映射的第二份深拷贝，改以行区间引用唯一布局，并移动复用未变后缀。

条件：Apple Silicon Mac16,10、16GiB、macOS 26.5.2、rustc 1.93.1、release、离线TestBackend。同机暂停其他构建和测试，以独立进程交替运行基线/候选三组。表内单位ms，是三次运行各项p50的中位数（冷绘每次只有一个样本，改宽每次为80/160/120三个样本）；不是性能门禁或跨机器保证。

| 回合 | cold_draw 前→后 | width_reflow 前→后 | append_draw 前→后 | stream_tail_draw 前→后 |
| --- | --- | --- | --- | --- |
| 10 | 14.708→14.727 | 0.956→0.922 | 0.170→0.174 | 0.178→0.175 |
| 200 | 14.488→13.968 | 14.529→13.907 | 0.181→0.178 | 0.180→0.177 |
| 500 | 35.863→34.654 | 37.345→35.137 | 0.179→0.183 | 0.179→0.177 |
| 5000 | 361.882→346.428 | 383.120→357.680 | 0.187→0.194 | 0.190→0.190 |
| 10000 | 711.736→702.613 | 762.491→706.281 | 0.194→0.199 | 0.207→0.199 |

主收益是减少内存重复持有与改宽成本，而不是再次大幅加速已经约0.2ms的末尾绘制：整套基准进程峰值RSS中位数由1284.453MiB降至954.922MiB（约25.7%，通过macOS `/usr/bin/time -l` 分别记录，包含该进程的所有规模样本）；10,000回合改宽约减少7.4%，冷绘约减少1.3%，不称冷绘有显著体感改善。10/200回合未观察到可感知延迟退化，真实终端体验仍未验。

同一候选的常规TUI回归559通过、13个显式ignored；大规模强制全量对照在10/200/500/5,000/10,000回合通过，跨屏复制与三宽度重排在500/5,000/10,000回合通过。500/5,000条消息的选择拖动基准p50分别为0.186/0.189ms（基线0.179/0.186ms），不能据单次快照样本宣称选择提速。恢复机制未改，仅复跑`history_display_scale`两项通过：500/5,000/10,000回合恢复p50为6.383/46.348/96.485ms（热文件缓存，非冷盘）。

常规测试若使用工程外的`CARGO_TARGET_DIR`，先建立当前工作目录的`target/`：既有模型选择器回归会输出`target/model-selector-preview.txt`，该测试文件不是构建缓存。测试结束可清理该预览。
