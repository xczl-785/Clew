# 2026-10-23 国际化技术交付

用户批准完整方案后连续实施。首批简体中文、繁体中文、英文覆盖TUI、CLI、模型配置/接入、安装器产品提示；主要交付是可扩展的消息、偏好和呈现边界。用户语言体验与机制理解尚未由本技术交付代为确认。

## 结果与设计取舍

- 745个类型化Fluent消息契约，3套完整语言资源；20个安装器共享消息，生成无额外用户依赖的PowerShell/Bash资源。
- `/settings`、`/language`、F8设置入口；启动优先级和独立用户设置见[现行能力](../capabilities/internationalization.md)。写入成功后才发布；损坏、未来版本、竞争与只读仓库保护均保留。
- `Text`保存原始数据、消息身份/命名参数和独立行列表，`LocaleSnapshot`显式传入呈现。状态和严重程度按枚举/事件确定，消除中文词匹配。旧测试的角色标签适配只在cfg(test)，生产走角色/状态入口。
- 保存/切换不修改用户、模型正文、历史事实、标题及源字节锚点。角色行有显式is_header，不用byte0猜测，避免产品消息正文被误当成标签。
- EventReader在转发每个事件后等待前台确认取消路由，守住快速F8/Esc的模态边界；普通Esc仍能独立发出任务取消。输入草稿与任务状态保持各自归属。
- 新模型证据保存结构化来源并提供本地化说明；旧缓存原始source保留兼容。配置、账号、目录与模型错误使用类型化呈现，不先存中文或英文快照。
- 参考Fluent运行时/选择表达式、系统首选语言API及Lazygit/Lingui的整体消息和翻译上下文做法；来源与当时取舍保留在[已通过方案](../architecture/internationalization-plan.md)，未复制外部大段实现。

## 验证证据

2026-10-23，Windows，锁定依赖，未调用真实模型：

| 检查 | 结果 |
| --- | --- |
| `cargo test --all-targets` | 824通过、0失败、12项既有忽略；报告 `target/i18n-delivery-tests.txt` |
| `cargo fmt` / `cargo check --all-targets` | 通过；最终check无警告 |
| 全资源/嵌套消息/复数/列宽/伪本地化 | 通过；所有领域schema均进入资源验证 |
| 偏好竞争、失败不发布、无关字段保留、未来schema拒绝 | 通过 |
| 三语界面与40/80/120列布局、源位置/草稿保留 | 新增9项国际化回归通过 |
| 第四语言扩展演练 | 仅修改临时副本的registry/resources即可生成，无业务修改 |
| 资源负例 | 缺词、重复、未声明key、占位符含间接term参数、引用环均被拒绝 |
| 安装器生成一致性 | `generate-installer-locales.py --check`通过 |
| PS与Bash语言/隔离安装回归 | 通过；另核验Windows PowerShell5.1 |
| 本机安装 | `scripts/dev-install.ps1 -Language zh-Hans`成功，默认debug安装已更新 |
| 安装后二进制 | 显式en/zh-Hans/zh-Hant错误提示均与对应资源一致 |

过程中旧测试的固定语言和命令列表预期已改为显式语言及新增设置命令；未弱化原工作区绑定、配置不覆盖和机器JSON断言。一轮model_runtime定向并发筛选曾漏捕获日志事件，单项复跑及最终全量均通过；本轮未修改该日志机制，不据此宣称已诊断或修复潜在测试竞争。

## 验证边界

不把终端字符网格测试当作全部字体、终端宿主或用户语言体验通过；繁体进行了独立措辞审校，仍以实际使用反馈继续校正。Windows系统语言与本机安装已运行；Bash在本机Git Bash验证，macOS/Linux原生系统检测未实机运行。未开展RTL、新增第四种正式支持语言、标题重生成、性能优化、模型生命周期重设计或真实API探测。原有10项二进制忽略测试和其他既有忽略项保持原边界。

文案要求由[本地化规范](../guides/LOCALIZATION_STANDARD.md)维护，现行行为和模块责任分别归[界面契约](../contracts/INTERFACE_CONTRACT.md#界面语言)和[架构](../architecture/ARCHITECTURE.md)。
