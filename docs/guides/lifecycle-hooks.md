# Lifecycle Hooks

Clew 支持本机确定性 `UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`Stop` 命令 Hooks。未配置时不启动子进程、不弹窗。Hooks 不生成任何命令权限，工具始终经过原有审批、Forbidden 与沙箱检查。

## 配置

按顺序读取 `~/.clew/hooks.json`、当前绑定项目的 `.clew/hooks.json`、`.clew/hooks.local.json`。后两者的内容哈希未经用户明确确认不会执行；内容一改旧信任立即失效。全局文件由用户本人管理，默认可信，无每次启动重复确认。

```json
{
  "stopHookMaxRetries": 5,
  "asyncLimit": 8,
  "hooks": {
    "PreToolUse": [{"matcher": "^run_command$", "hooks": [{"type": "command", "command": "python3 scripts/check-command.py", "timeout": 600}]}],
    "PostToolUse": [{"matcher": "^apply_patch$", "hooks": [{"command": "cargo fmt"}]}],
    "Stop": [{"hooks": [{"command": "cargo check", "async": true}]}]
  }
}
```

`matcher` 是工具名正则，空串匹配全部；Prompt/Stop 的匹配文本为空。命令在绑定项目目录执行，Unix 使用 `/bin/sh -c`，Windows 使用非交互 Windows PowerShell（`powershell.exe`），启动时将控制台输入、输出和原生命令管道编码统一为无 BOM UTF-8；JSON 输入、输出及错误反馈可保留中文。默认 timeout 600 秒，按命令覆盖。`.clew/hooks.local.json` 是本机配置约定；请在仓库 `.gitignore` 或本机 `.git/info/exclude` 排除它，Clew 不擅自改仓库忽略文件。

## stdin / stdout / 退出码

stdin 是 JSON，含 `hook_event_name`、`cwd`、`tool_name` 与事件数据。Prompt 有 `prompt`；Pre 有 `tool_input`；Post 有 `tool_input/tool_response/is_error`；Stop 有 `last_assistant_message/stop_hook_active`。仅传入有界摘要，不传供应商配置或凭据对象，凭据字段、已知敏感环境变量值与常见文本凭据格式会脱敏；脚本仍以用户权限运行并继承本机环境，不是隔离安全容器。环境不额外剥除，以保留可信通知/测试脚本使用其用户自有变量的能力；stdin及模型可见反馈仍脱敏。

退出 0 继续，退出 2 明确阻断。普通启动失败、非 2 错误、超时和不合法 JSON 仅诊断，不销毁主回合。stderr 最多反馈 16 KiB。stdout 可返回 `{"decision":"deny|ask","reason":"…","additionalContext":"…"}`，或 Claude 风格 `hookSpecificOutput.permissionDecision/permissionDecisionReason/additionalContext`。`allow`、修改参数、改权限或旁路沙箱等字段均不授予权限。

Pre 阻断成为该 Call 的 `not_started` 失败输出，模型可选其他方案；Post 在真实工具回执持久化后执行；并行批次先保存所有结果再运行 Post。Post 不能撤销已发生的动作，阻断反馈交给下一次采样；Post ask 经人工允许后继续，拒绝/超时停止当前轮且保留真实结果。任何事件的人审 Abort 都取消当前轮，普通拒绝不伪装为取消。Stop 明确阻断将候选回答保留在历史并继续模型修正，默认允许 5 次，配置最低 2 次，达到上限明确结束为未通过，而非伪称验收成功。Prompt 在写入模型可见历史前检查；拒绝的原文不写普通历史，不发起下一次模型采样，后续轮次和重开不会绕过。界面保留未确认提交/失败反馈供主人重试或修改，编辑被拒则原历史保持不变。运行中主人追加输入同样检查，内部协作输入不触发。已有有效 Prompt Hook 时，即便在结束边界接纳的追加也先检查再结束。ask 是单独人工确认，确认回执不能作为工具授权；之后仍走原授权与最终启动门禁。

## 异步与边界

`async:true` 不阻塞主回合，结果不能回头否决已发生动作。默认每会话最多同时 8 个，可用 `asyncLimit` 调整（最低 1）；满额跳过本次触发并提示。Stop 重试上限与 async 容量按全局→项目→本机的有效可信、启用来源中最后一个显式值决定；省略字段不会覆盖上层设置。取消停止所属轮的后台任务，关闭会话停止该会话任务；Unix 回收进程组，Windows 绑定 KILL_ON_JOB_CLOSE Job Object。主动脱离进程组的脚本不在 Unix 回收保证内；Windows Job 在启动后立即绑定；若绑定前进程已经退出，仍读取并处理其退出码和 stdout/stderr，不把合法阻断或 JSON 决策当作生命周期接管失败。启动至绑定间抢先脱离的子进程不在保证范围，原生回收实测结果见 [当前状态](../STATUS.md)。

配置文件最多 1 MiB，stdin 总摘要预算 64 KiB，stdout/stderr 各保留 16 KiB但持续排空；模型只保留本轮最近 16 条事件反馈，每条最多 16 KiB。项目哈希覆盖配置内容而非引用脚本及其依赖，与本机用户信任脚本的权限模型一致。无配置不创建状态文件；坏配置/坏 matcher 隔离，不阻断其他有效来源或正常会话。

参考：[Claude Code Hooks](https://code.claude.com/docs/en/hooks)、[Codex Hooks](https://learn.chatgpt.com/docs/hooks)。本实现限定上述四类确定性本机命令事件，不包含 HTTP/Prompt/模型型 Hook 或额外生命周期事件。

验证（Windows / Unix 共用）：`cargo test --locked -p clew --lib hooks -- --test-threads=1`、`cargo test --locked -p clew --test lifecycle_hooks --test hooks_stdio -- --test-threads=1`。Windows 直接执行系统 `powershell.exe`，无需安装 bash 或替代 shell；包含中文 stdin/stdout JSON、中文 stderr 与 exit 2、超时/取消/会话销毁的子进程树回收，以及绑定前已退出的确定性竞态回归。后者只在 Windows 编译运行。隔离本机子进程与脚本模型不代表真实供应商或用户主观体验；交叉编译不代表 Windows 实测。

## 用户管理

TUI 输入 `/hooks` 查看三层来源、状态、完整配置与当前 SHA256；审阅后显式输入 `/hooks trust project <hash>` 或 `/hooks trust local <hash>`。`/hooks revoke project` 撤销，`/hooks disable global` 禁用来源，`/hooks enable global` 重新启用。状态更改用配置锁与原子替换保存到 `~/.clew/hooks-state.json`，不改项目源码。

Desktop 设置页 → Hooks 提供同一后端的预览、哈希确认、撤销与开关。切换工作区时重建该页面，旧异步读取不会换绑新的项目。过期哈希确认返回 version_conflict，必须重看内容，不能信任未展示的新内容。全局仅需开关，不存在无效的“撤销用户本人全局信任”动作。

## 运行可见性与验收入口

触发、明确阻断和普通故障经 `RunObservation::HookNotice` 到双端同一观察通道；后台任务完成直接投递，不等待下一次用户提问。TUI 与 Desktop 只更新一个当前 Hook 提示，不按每次触发堆积通知墙。纯引擎消费者可读取最多 64 条待消费诊断。

生产回归 `cargo test --locked -p clew --test hooks_stdio` 使用真实 Clew app-server/SessionFactory、隔离 HOME、真实脚本和仅回环模型服务，覆盖 Stop 两次续修、主轮结束后异步错误可见、desktop-data 哈希信任/撤销/内容变化在同一会话即时生效。`desktop/test/e2e/hooks-ui-check.mjs` 使用真实组件/生产 CSS 与模拟桥，覆盖信任/撤销/开关/旧哈希/跨工作区迟到响应/英文；不把该模拟桥称为 Electron 原生 IPC 验收。
