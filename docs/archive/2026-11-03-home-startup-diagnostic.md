# 2026-11-03 主目录启动诊断

用户在Mac终端的`~`运行`codebase-agent`，报`log_path_inside_repository`和`StateInsideRepository`。使用安装版、隔离HOME、相同cwd已复现，退出1且未创建应用数据目录。

无`--repo`时，默认工作区就是cwd；Mac数据默认位于`~/Library/Application Support/CodebaseAgent`。主目录覆盖该路径，日志和会话各自按现有规则拒绝将应用自身数据写入目标工作区。此前安装验证未覆盖从主目录直接启动；这不是Seatbelt原生命令启动失败。

本轮改动仅将冲突转换为简繁英指引：切换具体项目目录或使用`codebase-agent --repo "<项目目录>"`；日志冲突也不再只显示内部reason。原有错误码和目录保护在存储层保留，不迁移用户数据、不自动替用户选择工作区。README补充启动要求。外置卷新生成的`._cli.schema.json`/`._cli.ftl`曾导致构建器误解析，构建扫描现在跳过AppleDouble名，原文件未删除。

验证：

- `cargo test --locked --offline -p codebase-agent --test startup_paths_macos`：先1失败/1通过（缺少可操作提示），修正后2通过。三语负例均不写应用目录；正例在同HOME下显式项目中创建会话和日志。
- `cargo test --locked --offline -p codebase-agent --lib i18n::tests`：7通过。
- `cargo test --locked --offline -p codebase-agent --lib logging::tests`：13通过；目录保护继续生效。
- `bash scripts/dev-install.sh`：本机debug构建安装成功。
- 安装版、隔离HOME、cwd=HOME：中文指引包含`--repo`，没有两项内部错误名，也未创建应用数据。
- 安装版、隔离HOME、`--repo`指向本工程：真实PTY观察到TUI进入备用屏幕；Ctrl+C退出0，没有调用外部模型。收据`local/mac-extraction-verification/startup-installed-receipt.json`。

原始日志位于忽略目录`local/mac-extraction-verification/`的`startup-home-red.log`、`startup-home-green.log`、`startup-i18n.log`、`startup-logging.log`、`startup-dev-install.log`和PTY收据。Windows日志CLI断言同步使用本地化消息，但本轮没有Windows原生运行。没有重跑无关全库、没有将前轮13项既有失败视作已修复。当前动作与验收仍由[STATUS](../STATUS.md)维护。
