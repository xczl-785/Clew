# 2026-11-03 PowerShell 对象输出修复

> 已关闭事项摘要（traceback-only）。当前状态见 [STATUS](../../STATUS.md)，索引见 [README](README.md)。

用户试用发现命令退出0但stdout仅换行。已在不经过MXC的真实PowerShell进程复现：动态执行脚本尾部追加exit会提前结束对象格式化。用户确认对齐Codex原生执行方式，并要求提交、推送、安装。

本片仅修改shell准备层：保留先初始化UTF-8再解析用户文本的入口，把末语句状态保存与进程退出分开，经Out-Default排空对象格式化输出后退出；解析失败默认返回1。不调整权限、MXC或命令生命周期。最初对齐Codex直接执行的方案在真实MXC环境复测出中文ParserError乱码，故保留现有编码入口，避免回退既有修复。回归覆盖对象输出、中文、普通/终止/语法错误、原生程序失败、显式退出及错误后成功；工具集成复测包含用户原命令。

对象输出回归先红后绿；297项库测试、3项普通命令集成测试通过。真实宿主MXC兼容测试通过，覆盖用户原命令、自定义对象、中文读写/异常/ParserError及退出状态；嵌套沙箱内backend_unavailable不记为产品失败或通过证据。`cargo fmt --check`与`git diff --check`通过。轻量复核确认退出前排空管线、解析失败返回1及原权限/回收边界保持。

`scripts/dev-install.ps1 -NoPathUpdate`已完成debug应用及配套MXC helper构建安装，未修改PATH，提交`5cc5ffb`已推送。用户已试用并确认“这条通过了”，本问题体验通过；该结论不扩展为所有命令或文件引用的验收。
