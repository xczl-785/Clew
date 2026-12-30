# resume完整ID入口修正交付

本页记录用户纠正后的ID入口实现与验证。当前门禁见[STATUS](../STATUS.md)，现行行为归[接口契约](../contracts/INTERFACE_CONTRACT.md#user-and-operator-views)，范围与职责见[修订计划](resume-startup-plan.md)。前轮[文件路径版](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/docs/archive/2026-11-10-resume-startup-delivery.md)仅作历史，其安装和测试不能代替本轮ID验证。

## 用户决定与实际变更

用户明确resume应识别对话ID，并要求所有resume写法保持一致。保留`tui`作为默认启动别名：`codebase-agent --resume <thread-id>`与`codebase-agent tui --resume <thread-id>`都只接受完整ID；不保留文件路径、前缀猜测、外部导入或路径fallback。`--repo`继续严格互斥，重复目标参数拒绝。`thread create/show/compact --state <file>`仍是文件维护命令，不属于resume接口。

`ConversationCatalog::find_thread`只读枚举应用数据`threads`的直接工作区分区，检查同名根日志，不递归子目录或加载无关历史。零候选报找不到，多候选报歧义；唯一候选核对内部ID、根身份、保存的仓库和分区归属。不存在的数据目录不创建，链接不能扩大范围。新增三类Catalog错误和对应三语提示。

CLI保存原始`resume_id`；`StartupTarget`另外持有宿主解析的内部PathBuf和RepositoryBinding，不将ID覆写为路径字符串。日志保护、ConfigStore和公共受管TUI共用该目标，正式打开后再核对实际Thread ID。模型管理、配置修复、权限及协作仍使用前轮已合流的正常流程。

上一轮为目录外文件resume新增的`owns_path`包装、TitleTasks前置guard和专用测试随退役消费者删除；当前会话路径来自受管目录，Catalog原有标题/改名/删除校验保留。没有为了兼容旧路径再增加第二种resume模式。

## 验证与复核

路径拒绝回归先运行，旧实现按路径接收`saved.jsonl`导致测试失败；随后调整参数与定位入口。Catalog新API由测试先行建立，首次因API/错误变体尚不存在而编译失败，后续实现后通过；不把这一编译失败冒充运行时复现。

| 检查 | 本轮结果 |
| --- | --- |
| `cargo test --locked --test conversation_catalog --test cli_views -- --nocapture` | CLI19通过；Catalog16通过、1项Windows符号链接特权测试忽略 |
| `cargo test --locked --bin codebase-agent resume -- --nocapture` | 8通过，包含两种入口、路径拒绝、保存绑定/内部路径、无模型修复、根/子方拒绝与既有生命周期匹配测试 |
| `cargo test --locked --bin codebase-agent tests::startup_targets -- --nocapture` | 1通过，repo/resume互斥及重复目标拒绝 |
| `cargo test --locked --bin codebase-agent conversation_title:: -- --nocapture` | 6通过，删除旧guard后受管标题生成、手动覆盖和超时行为保留 |
| `cargo test --locked --lib i18n -- --nocapture` | 8通过，覆盖新增消息三语格式与参数 |
| 格式与静态 | `cargo fmt --all --check`、`git diff --check`及本轮文档链接/锚点检查通过 |

CLI夹具将根Thread及权限元数据放入隔离应用数据目录，验证从其他cwd用两种写法定位同一完整ID；cwd中的同名伪日志、子目录、ID前缀和文件路径不会成为候选。加载链通过缺权限元数据/锁占用等实际回执在TTY前证明目标已定位，不把非TTY报错当成功恢复。找不到、损坏、失效工作区和歧义均不新建Thread或改写配置。

Catalog首轮有一处测试夹具未创建subagents父目录，修正夹具后通过；未因此更改产品的只读定位行为。删除旧外部resume专用测试后复跑完整CLI/Catalog组，最终计数以上表为准。Windows符号链接特权用例未运行，不能视为通过。

限定源码复核未发现阻塞：逐项核对精确ID、无路径fallback、分区/内部ID验证、同一保存工作区传递及正式打开身份复验。不调用真实模型、读取真实凭据、运行Codex参考仓或无关全仓测试；当前Windows定向结果不代表其他平台或全部用户界面体验已验收。

## 安装

标准入口`powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dev-install.ps1 -NoPathUpdate`成功，更新debug应用及既有helper，不修改PATH。构建产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与安装文件`C:\Users\Admin\.cargo\bin\codebase-agent.exe`的SHA-256一致：

`64DE0ED80F56429A05F0EDB10F600F5C2E1B7A5FD1F91CE3A9F488BC9332476B`

安装版额外通过6项启动错误烟测：顶层/tui的ID未找到、两种写法的路径拒绝、repo/resume冲突、重复resume。使用隔离且不存在的应用数据根，验证失败后没有创建数据目录；不调用真实模型。未以此声称真实窗口和完整用户工作流已验收。

## 用户验收与收口

2026-11-10，在提供现有根对话ID`thread-28236-1794274519213687800-0`及`codebase-agent --resume <ID>`命令后，用户反馈“验证通过”，要求更新文档并推送。本轮完整ID恢复入口按产品体验收口；实现提交为`9707325`，原方案归档，不再保留为待体验或待启动实现。

用户反馈证明此次已有对话的ID恢复体验通过；两种写法和错误分支另有上文确定性测试，不将这次人工确认扩大为所有平台、全部异常组合或其他前序主题已验收。Windows符号链接特权测试限制继续保留。此次只更新文档，未重复编译或测试代码。

后续按用户已选择顺序讨论主动请求模型提前压缩、Subagent协作界面，之后进入MCP；这些工作尚未启动，安排唯一见[STATUS](../STATUS.md)。
