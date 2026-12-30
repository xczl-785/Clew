# --resume 启动合流与完整ID定位计划

本计划已实施并经用户于2026-11-10验证通过，现归档为设计取舍与验证范围的历史依据，不再作为待实施队列。验收见[交付记录](2026-11-10-resume-id-delivery.md#用户验收与收口)，现行行为见[接口契约](../contracts/INTERFACE_CONTRACT.md#user-and-operator-views)。

用户明确目标：resume找到指定对话，采用其保存的工作区并载入对话，之后使用正常受管功能。软件内既有恢复语义直接复用，不另立恢复协议。

2026-11-10首轮按历史文件入口完成受管启动合流；随后用户纠正日常入口应接收对话ID，要求所有resume写法一致。本计划据此修订；先前文件路径版只作[历史交付](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/docs/archive/2026-11-10-resume-startup-delivery.md)追溯，不再作为兼容需求。本轮事实见[ID交付记录](2026-11-10-resume-id-delivery.md)，当前门禁唯一见[STATUS](../STATUS.md)，主动提前压缩、Subagent协作界面尚未启动。

## 入口与参数判定

保留`tui`作为默认启动别名，不保留独立恢复模式：

```powershell
codebase-agent --resume <thread-id>
codebase-agent tui --resume <thread-id>
```

两种写法均只接受完整对话ID，不接受`.jsonl`、绝对/相对路径、ID前缀或无参数选择器。内部文件路径由宿主定位；`thread create/show/compact --state <file>`仍是显式文件维护命令，不属于resume接口。

| 参数 | 工作区来源 | 初始对话 |
| --- | --- | --- |
| 无repo、无resume | 启动目录 | 空白 |
| 只有`--repo <root>` | 指定目录，保留原相对路径规则 | 空白 |
| 只有`--resume <thread-id>` | ID定位出的对话保存绑定 | 指定根对话 |
| 同时提供repo与resume | 无 | 参数冲突，不比较目录后放行 |

重复目标、缺值、多余位置参数明确拒绝，先检查参数再访问存储或配置。ID采用现有受管Thread命名字符：ASCII字母、数字、连字符和下划线。cwd不用于搜索对话，也不作为恢复工作区或失败fallback；其他参数沿各自现行规则解析。

## ID定位、身份与失败

`ConversationCatalog::find_thread`负责只读发现：在当前应用数据根`threads`的直接工作区分区中，只检查`<完整ID>.jsonl`根日志。不递归subagents，不加载所有历史，不扫描cwd/外部目录，不导入文件，不新增持久全局索引。

- 没有匹配时报告找不到ID；应用数据或threads不存在时不创建目录。
- 多分区存在同名候选时报歧义，不任意选择，也不使用cwd隐式消歧。
- 单候选经ThreadStore inspect核对完整内部ID、根/子身份、保存仓库绑定及分区归属；错放、损坏或失效明确失败。
- 不通过链接文件/目录绕开受管存储范围；正式open继续取得锁、复验绑定及权限元数据，启动接纳前核对实际Thread仍等于请求ID。
- 结构问题明确失败，不创建新对话；配置/模型问题保留目标进入正常修复，选模后打开同一Thread；用户显式新建或切换按普通界面处理。

## 架构与原逻辑处置

主范式沿用应用组合根、应用服务与领域对象，不建设启动策略继承、回调注册或第二个恢复/索引框架。

```text
CLI完整ID与参数校验
  → Catalog跨工作区定位 → ThreadStore inspect
  → StartupTarget（原始ID、内部path、保存workspace）
  → 同一目标初始化日志保护、ConfigStore、Catalog与SessionFactory
  → 公共ModelManagement / ModelRuntime / TerminalHost / 协作组
```

CLI拥有输入判定和目标传递；Catalog拥有受管存储查找及目录操作范围；ThreadStore拥有文件校验、锁及恢复事实；SessionFactory/ModelRuntime拥有软件内打开对话的公共装配和模型修复接续；TUI/协作owner保持原有生命周期，不因`tui`写法分叉功能。

原`managed_tui`分流和`run_resumed_tui`重复装配不恢复。文件路径输入和外部resume能力由ID入口替代；上一版仅为外部resume增加的`owns_path`包装、TitleTasks前置guard及专用回归随消费者移除，Catalog原有访问时校验保留。`/sessions`和resume均只选择受管路径，不保留退役入口的专属状态。

不保留“像路径就走旧入口”的兼容分支；不为歧义自动重命名或导入。不纳入跨机器迁移、移动仓库重绑定、最近会话、前缀补全、无界面执行，以及另两项功能。

## 实施切片与验证

用户已明确授权调整，按工作节奏连续实施，主方负责集成和交付：

1. ID发现：先补精确查找、无根无副作用、外部/子方排除、重名、内部身份/分区错配及损坏测试，再实现只读API。
2. 入口替换：路径拒绝先红，两种写法统一ID；定位结果进入既有StartupTarget，保留repo互斥、配置修复与公共执行；删除退役文件入口专属支撑。
3. 收尾：更新现行文档和历史边界，运行定向回归、格式与链接检查，标准构建安装、核对产物、提交推送。

验证优先使用Catalog/CLI集成、resume/参数/标题相关应用回归及本地化检查。隔离应用数据根与受管Thread夹具验证跨cwd、两写法和同ID，不调用真实模型或读取真实凭据。通过实际锁占用/权限元数据等回执在TTY前验证选中目标，不把非TTY错误当恢复成功；模型修复接续复用公共运行时测试。Windows链接特权限制独立报告。

轻量对抗审查覆盖从B按ID恢复A、不存在或重名不fallback、内部ID/分区错配不得启动、路径扫描前拒绝，以及子方不得通过递归或伪装根日志进入普通聊天。实际结果归交付记录，不从本计划推断用户已验收。
