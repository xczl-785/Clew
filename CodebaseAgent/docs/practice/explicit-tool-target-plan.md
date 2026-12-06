# 07a：原会话内显式工具目标

基线：`1cb426f`。目标：对话仍在 A，用户只交代去 B 做事；模型用正常的查找、搜索、读取、补丁、命令完成 B，A 的同名文件和原 Thread／项目绑定不变。路径参数描述去哪做，不是写入授权，也不是切换会话。

## 证据与决策

- CBA 的 `run_command.cwd` 已能按调用选择实际目录；`RepositoryAccess` 的读取树以及 `apply_patch` 的审批、执行同时假设 A，改调用文案或只给编辑器补参数解决不了。权限基线本已广泛读取且受 deny，工作区和已授权根可写；跨目录不意味着新授予写权。
- [Codex 0.174.0 shell](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/tools/handlers/unified_exec.rs#L86-L104) 在单次工具选择 workdir；[补丁](https://github.com/openai/codex/blob/2d42293d1d32079068f1e4ed8aa70fdbf146ec01/codex-rs/core/src/tools/handlers/apply_patch.rs) 在目标文件系统上验证并授权。借调用选址，不移植环境注册或变更 Thread。[OpenCode V2](https://github.com/anomalyco/opencode/blob/891bb1ba27226896e237752663fa4d9e5067ed1d/packages/core/src/file-access.ts#L19-L102) 分别表达实际目标和外部目录授权；CBA 复用自身权限，不复制其授权开关或默认规则。
- 四个仓库工具及 `apply_patch` 加可选 `cwd`（显式现存本机绝对目录），沿用 `run_command` 的同名参数；`cwd` 缺省时按 A，错误则按错误返回，绝不重试 A。路径和补丁 hunk / Move to 相对于该调用目录，不能靠 `..`、绝对 hunk 或别名跳出边界。本切片提供完整 B 工作流程，不支持同一份补丁跨多个独立根、不改变 shell 语义。读回显 `cwd` 和相对路径，修改回显精准路径，累计差异按真实绝对文件键，A/B 同名不串；A 原有相对显示不变。
- Repository 解析调用目录、复用范围及逻辑/真实对象守卫；Permission snapshot、原审批 broker（仅 exact 动作授权）和原写入 preflight 仍决定能否执行。将显式补丁实际解析出的根绑定到批准动作；Worker 不使用可以变换到另一个目录的原始别名，不为失效的目标请求另一项授权。缺权限仍走已有批准/拒绝语义，不因选择 B 取得读写。无宿主授权的库默认、Auto 审查器、Composer 发现、项目规则及 Thread 绑定保持原范围。不换 ToolRuntime，不加目录管理器、全局 cwd、UI、额外审批模式或跨项目配置继承。

## 渐进修改与出口

1. **固定反例 / 读查找**。在未改的生产工具上提交 A/B 同名证据测试，用 A 对话和显式 B 路径证明卡在原工具接口。实现调用内目录解析并串起 list/find/search/read。验证 B 发现→相对路径读回、缺省 A、缺失/无权/非目录明确失败、范围不外溢；既有只在 A 的路径/分页表现不退。
2. **编辑和授权**。让审批 hunk 路径与执行 I/O 一致，对全部 B 源/目标继续按原权限预检、真实复验与受管停止。验 B 可写时只改 B、只读/拒绝时两边不变、同名真实差异、原历史/Thread 和 A 文件不变；并验证别名对授权目标及链接守卫的影响。只同步受到影响的行为契约、能力及当前状态。
3. **真实受管入口与收尾**。通过实编 CBA STDIO（共用桌面后端）合成模型任务，用户只给目标；模型依次发现、搜索、读取、补丁、用相同 cwd 运行 B 自己的检查；监控原 Call/Output、退出码、两份文件字节与同 Thread。用现有批准拒绝负例检测实际不误写。跑必要 Rust 格式化、编译及已有定向测试，不打断用户或打开 Mac 窗口，不用真实模型或实际凭据。核远端祖先及确切候选、普通 FF、双读回、归档证据并清理本切片。Mac 可证的受管入口不代称 Windows 原生验收。

挑错：A/B 同名而模型漏传 B 时仍是正常的 A 缺省，宿主不能揣测自然语言；结果明确标目标并保模型调整闭环。显式坏 B 或无权限则失败不能改 A；不能内部用 shell 绕拒绝。一次调用选 B 不改变下一次缺省、App 工作目录或恢复后的绑定。
