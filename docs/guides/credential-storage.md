# 本地凭据存储

默认 `CLEW_CREDENTIAL_STORE=auto`：Windows 使用凭据管理器，macOS 使用用户 Keychain；写入时原生库不可用则以私有文件降级。Linux 通过 libsecret 官方 `secret-tool` 使用 Secret Service；未安装该工具或服务不可用时，`auto` 使用同一套 0600 文件降级。可显式选择 `keyring`（原生库失败即报告，不降级）或 `file`（不访问原生库）。修改环境变量后重新启动宿主。

模型凭据文件位于应用数据根的 `credentials/`，只含凭据，配置仍只保存引用。Unix 文件由属主读写（0600）并原子替换；Windows 文件使用当前用户 DPAPI 保护。保护内存清零、不含秘密的诊断和引用命名空间仍保持。请把这些文件当密码保存，不提交到仓库或公开共享。

已经写入 fallback 文件的账号继续更新该文件，避免钥匙串临时恢复导致轮换 token 丢失；读取时优先该文件。若无 fallback 且已有 Keychain 无法读取，保留 OSStatus/解锁提示，不把错误当作空账号。可以先运行 `security unlock-keychain` 解锁自己的用户钥匙串，或明确选择文件存储；程序不修改钥匙串 ACL、不弹系统授权框。

成熟方案参考：[Codex 认证存储](https://github.com/openai/codex/blob/main/codex-rs/login/src/auth/storage.rs)。仅复用存储选择语义；不复制其账号或 token 数据。

Linux 的 Secret Service 调用只在标准输入/输出传递凭据，不把秘密写进命令参数或错误信息；每次有 5 秒期限。`secret-tool` 不存在时允许清理 fallback 文件；已存在的服务无法确认删除时，文件仍清理，但会报告原生记录清理未确认，不假报已擦除。MCP OAuth、GitHub 与 Google 账号在 Linux 复用此存储选择。macOS 的 MCP 鉴权默认仍使用已有 Keychain 记录；显式 `file` 时复用 `credentials/` 的 0600 文件后端、不访问 Keychain，也不自动迁移原生记录或删除原生记录。 已授权的 Mac MCP 账号切换存储模式前，应先在原模式注销，再切换并重新登录；旧模式的授权标记不会自动变成新模式的有效账号。切换后仅清除新模式记录不保证擦除原 Keychain 记录。

Secret Service CLI 语义依据 [GNOME libsecret 官方实现](https://github.com/GNOME/libsecret/blob/main/tool/secret-tool.c)；隔离 CLI 夹具不代表真实桌面钥匙串/解锁流程已验收。
