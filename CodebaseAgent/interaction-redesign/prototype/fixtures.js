/* Deliberately local, invented fixture content. No provider or repository access. */
window.DEMO = {
  guides: {
    empty: '在底部输入任意问题；空白页也不移动输入区。',
    complete: '向上阅读 → 拉宽窗口 → 追加新消息，检查阅读位置是否保留。',
    running: '约 12 秒的模拟运行；打开观察栏选旧事件，或按 Esc 取消。',
    toolFailure: '工具失败不等于整轮失败；观察主状态继续前进并最终完成。',
    modelFailure: '观察栏关闭时也能看见失败；可以直接重新提问。',
    compact: '压缩状态保持可见；等待 checkpoint 出现，也可取消。',
    restore: '旧对话与 checkpoint 可读，但不会伪造旧会话时间线。'
  },
  question: '介绍一下这个程序：入口在哪里？它直接调用哪个函数？',
  answer: [
    ['h3', '程序概览'],
    ['p', '这是一个小型 Rust 二进制示例工程 fixture-rust-sample。入口负责读取参数、组装请求，并把业务处理交给独立函数。程序没有后台服务，也不会修改输入文件。'],
    ['h3', '1. 从入口开始'],
    ['p', '可执行入口位于 src/main.rs 的 main 函数。它先读取命令行参数，再直接调用 app::run；正常结果写入标准输出，失败则显示错误并返回非零退出码。'],
    ['pre', 'fn main() {\n    let args = Args::parse();\n    match app::run(args) {\n        Ok(report) => println!("{report}"),\n        Err(error) => eprintln!("{error}"),\n    }\n}'],
    ['h3', '2. 职责与调用关系'],
    ['p', 'main 只承担进程入口职责。app::run 负责协调执行顺序；parser::parse 负责解释输入；report::format 负责生成最后呈现的文本。把这几层分开，能让解析逻辑脱离终端运行并独立验证。'],
    ['pre', 'main\n └─ app::run(args)\n     ├─ parser::parse(&input)\n     └─ report::format(&result)'],
    ['h3', '3. 目录结构'],
    ['pre', 'Cargo.toml\nsrc/\n  main.rs        进程入口\n  app.rs         业务协调\n  parser.rs      输入解析\n  report.rs      结果呈现\ntests/\n  integration.rs'],
    ['p', '如果你要理解数据如何变化，建议从 app::run 继续向下看；如果关注错误如何传递，可以对照 parser 的返回类型和 main 的错误分支。它们是两个不同的问题，分别沿调用关系和返回路径阅读会更清晰。'],
    ['h3', '4. 一个具体执行场景'],
    ['p', '用户运行程序并传入输入文件。入口先完成参数校验，业务层读取数据并交给解析器；解析成功后生成报告。解析失败会沿 Result 返回，不继续格式化，也不把失败当成空结果。'],
    ['p', '阅读锚点示例：这一段刻意保留较长的连续文本，便于尝试窗口宽度变化。现在可以把本段放到视口顶部，然后从普通切换到宽屏，让右侧观察栏出现。预期仍看到原来正在读的文字，而不是回到对话顶部或最后一条消息。'],
    ['h3', '5. 下一步可以查看'],
    ['p', '继续追踪 app::run 的输入与返回值；或者选择一个失败场景，确认错误最终在哪里转换成用户能理解的提示。上述文件名和代码均为本原型的模拟资料，不代表真实仓库分析结果。']
  ],
  events: [
    {name:'模型请求', state:'完成', detail:'模型返回 2 个只读工具调用。\n这里只展示收到的响应，不推断模型内部阶段。'},
    {name:'list_files', state:'完成', detail:'arguments\n{"path":"src"}\n\noutput\n{"paths":["main.rs","app.rs","parser.rs","report.rs"]}'},
    {name:'read_file', state:'完成', detail:'arguments\n{"path":"src/main.rs","start":1,"limit":80}\n\noutput（模拟）\n1  fn main() {\n2      let args = Args::parse();\n3      app::run(args);\n4  }'},
    {name:'read_file', state:'完成', detail:'arguments\n{"path":"src/app.rs","start":1,"limit":100}\n\noutput（模拟）\n业务入口依次执行 parse 与 format。'},
    {name:'模型请求', state:'完成', detail:'根据工具证据生成最终答复。\n最终答复一次性呈现，非 token 流。'}
  ]
};
