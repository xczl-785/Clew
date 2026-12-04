# 本地桌面 · 输入工具栏

## 能从入口做到什么

| 场景 | 实际入口与作用域 |
| --- | --- |
| 添加上下文 | 点击输入栏左侧「＋」→「引用项目文件」，只把校验过的相对路径放到当前光标/选区，不读正文、不上传、不提交。异步文件选择回执不会覆盖已切换的会话或后续编辑。已有会话的 `@` 候选仍沿既有空闲侧车路径；首问可使用原生选择。旁边的「查看技能」只打开当前项目的实际技能目录，不启用、安装或显式触发技能。 |
| 首发工作范围 | 用输入框的项目选择器选已登记的本机项目或已有工作树，或「打开文件夹…」。左侧项目行只展开/折叠；也可用项目菜单「打开项目」进入。切到该项目独立的空白对话，原项目的草稿留在原处，不迁移历史、改 Git 或寻找远程主机。已连接或已保存对话不提供迁移入口。 |
| 模型启动配置 | 右侧「模型配置」中，「首次发送时」／「下次续写时」为未持本桌面写者的当前对话选择已有、可见的配置，不需要重开应用。本窗口切项目/会话仍独立保留该选择，不改配置文件或 CLI/TUI 共享默认；关闭窗口后不保证记住。首次输入或自然续写时才交随包 Rust 的现有 `--profile`，已保存会话仍使用原 ID。CBA 在启动时重新验证；失败保留草稿。已连会话不提供立即热切换。 |
| 推理与权限 | 模型面板的「共享配置」对该配置的**已声明**推理等级复用现有版本校验，不显示为正在执行的实际等级。首发栏的「默认权限」入口展开「新会话默认权限」，复用原生放宽确认与配置事务，不能改变已连接或恢复会话的权限。取消、失效、并发冲突不自动重试写操作。 |
| 活动交付 | 平时发送，正在执行时插话、排到下一轮或停止；待发仍在输入上方。窄宽保持同一行，压缩次要标签为具名图标，保留「模型」「默认权限」文字以区分动作与状态，不改变待审批/锁/失败语义。无项目仍从主区打开；归档或状态不可验证时不新增可执行入口。 |

不接实时模型/推理/权限热状态、结构化技能引用、附件上传、语音、环境创建/迁移、OpenAI 云、服务速度或账户配额。输入框不是替代设置的第二套状态来源；产品行为仍按 [桌面本地能力](../desktop-local.md)、[本地 app-server 协议](../app-server-stdio.md) 与 [界面契约](../../contracts/INTERFACE_CONTRACT.md)。没有可验证权限或可用模型时不画假选择。

## 对照和验证边界

- [Codex 官方截图和说明](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=9)确认把附件式入口与发送放入输入栏操作带；[官方功能索引](https://learn.chatgpt.com/docs/features)区分增加上下文与插件。它们不证明任意版本/状态都有相同按钮。
- [Codex 工作树](https://learn.chatgpt.com/docs/environments/git-worktrees#getting-started)与 [插话和队列](https://learn.chatgpt.com/docs/prompting#steering-and-queuing)分别是运行上下文与跟进动作的参考。CBA 不模拟 Codex 建树或交接；[Codex 的协议覆盖能力](https://learn.chatgpt.com/docs/app-server#turns)也不等于本地 CBA 已有热切换。
- 隔离 Rust 启动原理：匿名本地合成模型下，显式 profile 真实请求中的 model 与默认 profile 不同，随后按原 ID 释放/恢复仍可带显式配置，配置字节未变。该实验不是界面实测。
- 自动化渲染：先构建，再在 `desktop` 配置 `CHROME_BIN` 运行 `node src/renderer/composer-controls-check.mjs`。覆盖弹层键盘、路径引用/迟到回复、同名配置、配置冲突/取消、工作区草稿分离、合成 IME、首发几何以及真实调用边界的桥接断言。渲染器替身不能替代独立 Electron 安装包、原生输入法和普通 TUI 的真实锁验证。

## macOS 包：真实 CBA 与独立 TUI

隔离包 `728345e` 的 asar `9e211d651e7aa28dbd0957a8bd8f9403a8ce54f10c7d8e99a2e10b2ae4d30928`、随包 Rust `fc2a512f38b52cd3bce88d058abe290e848a0c3dbad2587ab7a419d31e60acca`。独立实跑 **6/6**。两个真实合成 Git 根各留草稿；未选择时发送给 loopback alpha，显式模型用真 Rust 发送给不同端点的 beta（明确检查模型 ID，未写全局默认）。独立普通 TUI 仍持锁时发送零请求、保留原稿；退出后以同 ID 仅发一次 beta。能引用相对路径、打开实际技能窗口，已声明推理由中改高并保存共享配置，取消原生权限确认不改 Ask。710 和宽窗打开模型弹层不溢出。[宽窗](desktop-composer-images/01-wide-scoped-profile-controls.png) · [710px](desktop-composer-images/02-narrow-profile-modal-in-viewport.png)。

这些截图基于改文案前冻结的包；随后独立视觉反馈改短「首次发送时 / 下次续写时」以及窄窗维持「模型 / 默认权限」的可见文字。Native 测试预置的只有文件选择和原生确认返回，图片展示真实 Electron 渲染，无用户数据。IME 验的是原生包收到模拟 composition/229 事件不会误发，**未实测系统级中文输入法**。Windows 原生标题栏和 Windows 安装仍未运行。

复跑：在 desktop 工作目录，指定 `CBA_QA_TMPDIR` 和 `node test/e2e/desktop-composer-check.mjs --packaged … --cli … --fixtures "$PWD/test/e2e" --artifacts … --layout-evidence`。CLI 使用随包对应的独立安装路径；模型全走合成夹具，不需要 API Key。

## 最终整合包

真实 Mac 包代码 `20119ba883d975de76b9a0621d6b42e60e023909`，严格验证本地签名；asar SHA-256 `44dad43a8dbe186c9f7507c35d457d9e4ea3a3298845343e5b10b964aaa643d5`，随包 Rust 与上一份一致。整合实窗 **45/45**：输入栏 7、窄窗防误发 5、项目多展开 3、共享会话生命周期 14、工作台回归 11、查找/用量/审批 5。宿主 19/19；三套隔离浏览器分别为 19、9、8，另有类型、格式、构建检查。这些分母互不冒充 Windows 或系统级输入法实测。

[820px 常态历史三栏](desktop-composer-images/03-820-three-panes-with-composer.png) · [820px 新对话三栏、两项新标签](desktop-composer-images/05-820-three-panes-fresh-model-permission-labels.png) · [680px 上方分屏审阅不挡键入和工具栏](desktop-composer-images/04-680-stacked-review-with-composer.png)。窄窗实测路径不能因为审阅先出现便视作遮盖；验证的是边界不重叠且可真实键入、打开「＋」。引用测试以真实按键恢复/编辑并先确认夹具草稿已持久化，再量得文件只插在光标位置，不读内容或发消息。
