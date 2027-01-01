# 本地凭据存储

默认 `CLEW_CREDENTIAL_STORE=auto`：Windows 使用凭据管理器，macOS 使用用户 Keychain；写入时原生库不可用则以私有文件降级。Linux 等无原生库的平台使用文件。可显式选择 `keyring`（原生库失败即报告，不降级）或 `file`（不访问原生库）。修改环境变量后重新启动宿主。

模型凭据文件位于应用数据根的 `credentials/`，只含凭据，配置仍只保存引用。Unix 文件由属主读写（0600）并原子替换；Windows 文件使用当前用户 DPAPI 保护。保护内存清零、不含秘密的诊断和引用命名空间仍保持。请把这些文件当密码保存，不提交到仓库或公开共享。

已经写入 fallback 文件的账号继续更新该文件，避免钥匙串临时恢复导致轮换 token 丢失；读取时优先该文件。若无 fallback 且已有 Keychain 无法读取，保留 OSStatus/解锁提示，不把错误当作空账号。可以先运行 `security unlock-keychain` 解锁自己的用户钥匙串，或明确选择文件存储；程序不修改钥匙串 ACL、不弹系统授权框。

成熟方案参考：[Codex 认证存储](https://github.com/openai/codex/blob/main/codex-rs/login/src/auth/storage.rs)。仅复用存储选择语义；不复制其账号或 token 数据。
