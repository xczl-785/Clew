# M3 启动探针：未进入文件观察

2026-09-11，CLI 0.153.4；本机源码对照版本 2c9ab84。通过当前 Agent 工具的默认受限执行环境运行 `python scripts/m3_readiness.py`，未请求提权。实验目录为 `.lab/m3/20260911T091407Z-eb1dddf5/`，首次新建，没有复用旧证据。

## 实际结果

- 子 CLI 退出码 1，没有超时；stdout 为空，stderr 为 `windows sandbox failed: CreateRestrictedToken failed: 87`。
- 没有 `M3_CHILD_STARTED` 输出。`sandbox.log` 中的 START 是沙箱准备日志，不足以证明目标进程已创建。
- 预置 input.txt 仍为 `M3 input\n`，outside 为空；允许写入、越界写入和前序效果保留三项均未执行。
- 后续单独使用 OpenProcessToken(TOKEN_QUERY)/IsTokenRestricted 只读检查当前工具进程，返回 true；脚本随后增加同样的只读记录，语法检查和该函数检查通过，没有重新运行沙箱探针。原 request.json 保留初次运行字节，不补写新字段。

原始文件：request.json 是实际 argv、cwd 与子进程环境覆盖；result.json 是退出与文件检查；stdout.bin/stderr.bin 为捕获的原始字节；requested-config.toml 为本次配置；sandbox.log 为实验 Codex home 中日志的原字节副本。这里不包含凭据或真实 Codex 配置。

## 已确认与未确认

显式请求使用 m3 Profile：全盘可读、仅 allowed 可写、network.enabled=false、windows.sandbox=unelevated，且仅向子进程指定新的实验 Codex home。TEMP/TMP 位于 allowed/temp。未请求模型、API 或审批升级；未运行包含联网检查的 doctor。

本地源码 token.rs:481–493 表明错误来自 CreateRestrictedToken 调用；与目标文件访问失败分属不同阶段。正确 CLI 语法与隔离配置仍出现同样报错，故不能只归因于上次误写 windows 参数。当前进程已有受限令牌，但它是否导致错误 87 尚未证明。请求配置不等于已验证有效权限；本轮未获得已启动进程内的权限证据。

启动准备在实验 codex-home 内生成 cap_sid、.sandbox 日志及 tmp/arg0 文件，这些是设施准备副作用，不是目标命令副作用。未删除这些文件，也不把 outside 为空解释为访问拒绝成功。

## 下一对照的交接

待学习者参与：在普通、非管理员 PowerShell 中从工程目录运行 `python scripts/m3_readiness.py`。脚本每次新建目录，只运行一次“打印启动标记并退出”的内层沙箱探针；不自动重试、不切 Elevated、不运行三个文件观察、不修改真实 Codex 配置。它会输出运行目录并保存实际证据。此对照只用于区分执行环境影响；若仍失败，不自动扩大环境修复。

注意：脚本成功也仅表示目标进程启动，不代表写入范围和网络限制已运行验收。恢复 M3 文件观察前仍须核对有效权限。当前阶段与下一动作只看 STATUS。
