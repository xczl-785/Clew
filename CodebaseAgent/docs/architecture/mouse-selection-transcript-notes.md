# Codex 鼠标选择与 transcript 链路核对

来源：本地 Codex 仓库，HEAD `cb552fb7e`。以下路径均相对该仓库；仅静态阅读，未运行 Codex 测试、未做 Windows Terminal／ConPTY／tmux 实机选择与剪贴板验证。不是对所有 Codex 发布版本的承诺。

## 已核实的实现事实

### 选择时保留所见版本，不暂停 Agent

- `codex-rs/tui/src/transcript_view/selection.rs::begin_selection`：先通过 `hit_test` 得到文本锚点和布局，再 `capture_snapshot`；选择保存 start/end、原始选择单位、拖动状态及是否原本跟随尾部。原本跟随时改为保持阅读位置。
- `snapshot.rs::ViewSnapshot` 保存历史 cell 的 `Arc` 集合、按 `EntryKey` 固定的 `TextLayout`、活动身份；`capture_snapshot` 还固定 live tail 的布局。`snapshot()` 优先选择中的快照，再取 `held_reading`。这隔离显示修订，不是停止模型输出或工具执行。
- `snapshot.rs::hold_live_reading`：正在阅读 live、可变高度或动画 cell 时保留对应版本；导航到仍存在的稳定 cell 才释放。`rewrap_snapshot` 按新宽度重排固定版本，而非换成最新正文。
- `selection.rs::end_selection`：空点击且原先跟随时恢复 Latest；真实选择不会一律跳到底部。搜索仍有效或阅读锚点对应 cell 已被替换时，将选择快照转为 `held_reading`。所以“结束高亮”不等于“马上丢弃正在阅读的旧版本”。

### 复制来自逻辑文本，软换行与装饰有明确边界

- `transcript_view/text.rs::TextLayout` 分开保存逻辑文本 `text` 与宽度相关 `TextRow`；行内有源范围、前缀列数和 `line_end`，后者在软换行／合成行上为空。显示换行和合成 disclosure 控件不进入逻辑正文。
- `text_logical.rs::logical_lines` 依据 `LogicalLineSource` 的共享来源和范围还原逻辑行；`LogicalLine::append` 排除 `prefix_bytes`，续行缩进独立保存。没有来源信息时回退到 `LogicalLineSource::from_line`，不能把所有渲染输出都等同于原始消息正文。
- `text_selection.rs::SelectionUnit::range`：双击按 Unicode 单词边界，三击按逻辑行；逻辑行范围包含真实换行，不以当前屏幕的折行作为行尾。
- `selection.rs::selected_text` 读取逻辑布局的选中范围，并用 `TextLayout::separator_after` 连接；同源片段可恢复原始间隙，其他逻辑条目使用换行。控制字符过滤仍保留 `\n`／`\t`。
- `selection.rs::copy_selected_text_with` 另经 `TextLayout::copy_lines`、`markdown_copy::selection/literal_selection` 处理富文本来源；整段回答或代码块复制模式还有独立载荷。不能简单概括为“复制屏幕每行”或“任意选择都直接截原 Markdown”。
- 代码中的对应测试证据入口：`text_tests.rs::copying_wrapped_text_preserves_only_hard_newlines`、`command_and_output_copy_preserve_hard_lines_across_resize`，以及 `diff_source_tests.rs`、`source_cell_tests.rs`。这里只阅读测试意图，未执行。

### 捕获鼠标与终端原生选择是不同所有者

- `tui/alternate_screen.rs::AlternateScreen::configure_input` 在允许捕获时启用鼠标报告与 SGR 编码；`EnablePointerCapture` 包括 `1000/1002/1003`，另写 `1006`。关闭捕获走 `disable_mouse`，并恢复 alternate scroll；Windows 有专门的控制台路径及清理。
- `tui/tmux.rs` 只在所在 tmux session 明确报告 mouse off 时抑制捕获，不能据此推导所有环境默认都走原生选择。
- 应用自己的选择靠收到的 mouse/key 事件；终端原生高亮和 Copy 是终端自己的状态。源码不能证明特定终端中 Shift 拖动必然绕过捕获。尤其 `input.rs::pointer_down` 明确把“应用收到的 Shift 点击”解释为延长现有选择。
- `text_selection.rs::is_copy_key` 识别 Ctrl+C、Super+C、Ctrl+Shift+C 与 Ctrl+Insert；注释指出 Windows Terminal 在没有原生选区时可能转发 Ctrl+Insert。这是应用快捷键入口，不等于应用能读取终端原生选区。
- 复制结果分 Confirmed／Pending／Unconfirmed／Busy／错误；`copy_selected_text_with` 与 `finish_copy` 按确认结果和策略决定是否清选区。未确认的终端写入不冒充已成功复制。

### 展开点击与拖选没有采用一个通用优先级

- `transcript_view/input.rs::pointer_down`：普通交互模式、无修饰键时，先 `toggle_disclosure_at`，命中即返回，之后才开始选择。
- `disclosure.rs::toggle_disclosure_at` 同时检查 disclosure 所在行与列范围，再按真实 activity 身份展开；不是整条工具行都抢占选择。Selection 模式通过 `handle_selection_mouse` 禁止激活这些控件。
- 普通链接会记录按下目标，在释放且没有拖动、仍命中同一链接时才打开。拖出后再拖回原点也仍算选择；滚轮会清除指针状态。右击有选区时可产生 Copy；释放非空选区只在策略启用时自动复制／发布 PRIMARY。
- `rendered_selection.rs::RenderedSelection` 是另一条路径：仅截取上次完成帧中注册的被点击矩形，其余区域继续更新；拖动取消 `pressed`，静止释放且无选区才返回 `RegionAction::Click` 重放装饰点击。它复用 TranscriptView 的手势，但 `surface_lines` 来自字符缓冲的物理行，不能保证恢复 transcript 的源换行语义。不能把此处“释放后点击”的规则错误套到前面的 disclosure 路径。

## 对 CodebaseAgent 的建议（不是已实现能力）

1. 对话正文优先走源位置驱动的选区：消息／活动身份、正文偏移、宽度相关命中映射分离。用户背景内边距、`›/◇`、工具折叠符、代码框线不能靠事后删字符处理；它们应有明确的非正文映射。代码实际缩进和硬换行必须保留。
2. 流式期间固定选中的显示修订，后台事实继续更新；取消高亮、恢复阅读、回到底部应分别定义。只冻结屏幕坐标或只暂停自动滚动，都不足以保证同一选区仍对应同一内容。
3. 首先明确工具点击合同。若保留按下即展开，命中范围应限定到披露控件；若希望整条标题既可拖选又可点击，应改为按下候选、拖动取消、静止释放激活，并验证原有鼠标命中和键盘展开。两种规则不能不加区分地叠用。
4. 原生终端选择只作有说明的互操作途径，应用选择与剪贴板确认各自拥有状态。需要实测终端拦截快捷键、Shift 绕过、ConPTY、失败复制保留选区；静态阅读不能代替这些验证。
5. 最小验收场景：窄屏代码跨软换行复制仍是原命令；跨段保留硬换行；拖选期间追加／替换 live；缩放后选区不漂移；从工具名称拖动不误展开；复制失败不丢选区；背景装饰不进入粘贴结果。先定义这些外部语义，再决定是否需要类似 snapshot 的所有权结构，不直接移植整套 Codex transcript。
