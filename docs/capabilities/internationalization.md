# 界面语言与国际化

此文档描述已实现的语言入口、维护方式与验证范围。可观察行为以[界面契约](../contracts/INTERFACE_CONTRACT.md#界面语言)为准，文案质量按[本地化规范](../guides/LOCALIZATION_STANDARD.md)执行。

## 使用

支持 `en`、`zh-Hans`、`zh-Hant`；`auto` 跟随系统。进入 `/settings` → Language，或直接输入 `/language`。`/settings` 在空闲和运行中均可打开设置；方向键选择、Enter 保存，Esc 返回上一级。设置页中的 Esc 不取消后台任务，也不清空问题草稿。Ctrl+R 重新加载偏好，长错误可用 PgUp/PgDn 阅读。

一次启动的选择顺序为全局前缀 `--lang` → `CODEBASE_AGENT_LANG` → 用户 `settings.json` → 系统首选语言列表 → 英文。显式 `auto` 直接使用系统，不继续采用低优先级的已保存语言。例如 `codebase-agent --lang zh-Hant tui --repo <path>`。界面选择保存后立即应用；下一次启动仍遵循上述顺序。

设置文件位于用户数据根，与模型 `config.json` 分开，不随 `--repo` 或 `--config` 改位置。应用读取不创建文件；保存采用锁、版本比较和原子替换，保留无关字段。损坏、未来版本或外部修改不会被静默覆盖，写入失败不发布新语言。

安装脚本使用 `-Language` / `--lang` → 环境变量 → 系统 → 英文，不读取用户偏好；参数及系统信息输出的原始技术数据保留。Windows/macOS 获取系统首选语言列表；其他 Unix 遵循 `LC_ALL`、`LC_MESSAGES`、`LANG`，非 C/POSIX 时采用 `LANGUAGE` 的候选顺序。

## 维护和扩展

- `locales/manifest.json` 注册 ID、自称、语言、script、地区及默认匹配规则。界面直接从注册表列出语言，不按语言写业务分支。
- `locales/*.schema.json` 分领域定义稳定语义键、命名参数类型、上下文和可选终端列宽预算。每个 key 只有一个定义。
- `locales/<id>/*.ftl` 提供完整 Fluent 消息。`build.rs` 检查完整性、重复、参数契约、引用和循环，并生成类型化 Rust 工厂。新增文案必须同步三语言；不能靠运行时回退掩盖漏翻。
- `src/i18n/` 保存不可变资源与显式 `LocaleSnapshot`。`Text` 区分原始文字、结构化消息及独立行列表；产品文本在显示边界解析，没有可变全局语言。不要先翻译再把字符串存进历史或状态。
- `src/application_settings/` 拥有优先级、系统语言、用户偏好和保存后发布。TUI 负责输入路由和布局失效，不拥有持久事实。
- 模型/用户正文、路径、模型 ID、协议字段、JSON 键及日志代码保持原值。旧模型缓存的原始出处文字保持兼容；新出处附带结构化来源，展示时翻译说明。
- 安装语言库与词条在 `scripts/installer-language.*`、`locales/installer/messages.json`。修改后运行 `python scripts/generate-installer-locales.py`；生成物供 PowerShell/Bash 直接读取，模板替换不执行参数。当前 `package-tui.*` / `install.*` 入口不接入该语言库，不提供安装语言开关；不能将语言库测试等同于这些入口已本地化。

加语言：注册 manifest，补全相同 key 的 FTL 和安装词条，重新生成安装资源，运行下列验证。还需按语言审校术语、复数、长参数及窄窗口；RTL 等新排版方向需要独立验证。

## 验证入口与边界

`cargo test --all-targets` 覆盖资源格式、嵌套消息、复数、列宽预算、伪本地化、偏好竞争、保存失败和三语布局。`python scripts/test-localization-extension.py` 在临时资源副本中添加第四种语言，并确认缺词、重复、未知 key、错误参数及引用环会被构建拒绝；先运行 Cargo 以生成构建校验器。

安装语言库回归在 `scripts/tests/installer-language.Tests.ps1`、`installer-language.test.sh` 中；打包与 staging 回归在 `scripts/tests/package-tui.Tests.ps1`、`package-tui.test.sh` 中；`python scripts/generate-installer-locales.py --check` 检查生成物一致性。

Windows 上的系统获取与安装已经验证；Bash 脚本在本机 Bash 环境验证。macOS/Linux 原生系统语言 API、不同终端字体与真实用户语言体验未由这些离线测试代替。模型请求不参与语言切换，不为翻译调用模型。

## 桌面接入

通用设置提供相同四项。桌面 Rust 读取与 TUI 共用的 `LanguageController`、`SettingsStore` 和系统语言探测；启动遵循环境变量 → 共享偏好 → 系统 → 英文（桌面不额外提供 CLI 的 `--lang` 参数）。显式选择保存成功后立即应用，本进程选择可覆盖启动环境值；下次启动环境仍优先，与 TUI 一致。持久文件仍只有共享 `settings.json`，版本冲突、损坏或未来格式不覆写；重新读取后才能按新版本再保存。

桌面的产品文案覆盖主窗口常用操作、输入及回执、执行与审批、对话查找、工作树审阅、全局会话搜索与归档，及设置中的通用／外观、快捷键、工作区、模型与接入、ChatGPT 账号、MCP 管理和 Skills。译文来自明确的作者文案表或局部三语参数，在展示边界选择；不扫描 DOM，也不翻译消息正文、首问、项目名、路径、模型与工具名、输出、参数或命令字。切语言不重开对话或请求模型。

本轮补齐常用产品文案，并未进行全客户端的逐字审校；罕见的宿主诊断、历史日志和外部原文不统一改写。新增文案仍应把明确的作者标签与原始数据分开。见合并验收入口。

本轮真实 macOS Electron + 生产 Rust 验证三种显式语言、系统跟随、共享文件冷启动、环境优先级、CAS 冲突及损坏/未来格式保护；英文不可逆确认取消和默认焦点亦覆盖。Windows 原生语言 API/输入法与全量人工语言审校未在本轮执行。见桌面会话与编辑验收。
