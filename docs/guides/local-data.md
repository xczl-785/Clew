# 本地数据与维护

本文说明当前保存位置、备份边界和Windows维护脚本。行为约束见[模型服务规则](../../capabilities/model-services.md#行为规则)，模块职责见[模型接入架构](../architecture/model-access.md)，历史搬迁结果见[交付记录](../archive/2026-11-12-model-access-storage-delivery.md)。

## 保存位置

默认应用根为`~/.clew`：Windows从`USERPROFILE`解析，macOS/Linux从`HOME`解析，不再查找旧平台根。使用`clew config path`查询所选配置；`--config <文件>`只改变配置来源及其辅助文件，不改变会话、日志等整个应用根。安装程序和MXC helper仍位于安装目录。

| 数据 | 位置及维护含义 |
| --- | --- |
| 接入及其他配置 | 默认`~/.clew/config.json`；含models、权限、技能等设置，不能整份当缓存删除 |
| 模型工作状态 | `<配置文件>.model-state.json`，保存随机盐、最后有效选择与成功思考偏好；清目录缓存应保留它 |
| 模型目录缓存 | `<配置文件>.model-cache.json`，保存目录和作用域证据；缺失/损坏可重新发现，不丢工作状态 |
| 配置恢复副本 | `<配置文件>.bak`与`.rejected`分别保留有效配置和修复前坏内容；不是脱敏导出，也不是完整账号/会话备份 |
| API key | Windows Credential Manager、macOS 用户 Keychain，或显式环境变量；配置只保存引用，复制配置不等于复制密钥 |
| ChatGPT账号 | `<配置文件>.siwc/`账号记录：Windows DPAPI；macOS Keychain优先或统一策略的0600属主文件，不属于可丢弃目录缓存 |
| 全局设置、会话、日志 | 应用根下`settings.json`、`threads/`、`logs/`；会话搬移须保留sidecar，不改写JSONL |
| 技能、全局规则 | 应用根下`skills/`、`AGENTS.md`及`AGENTS.override.md`，作者内容不可当作缓存删除 |
| 系统内置技能缓存 | `skills/.system/`，由内嵌包和所有权marker管理；程序升级或文件缺失时恢复，不在这里编辑用户技能。失败仅诊断隔离系统来源，见[Skills规则](../../capabilities/skills-local-packages.md#系统内置包) |

旧 `model-memory.json` 不读取或转换。macOS Keychain 须由系统为当前进程提供无交互访问；锁定、无权限或无法读取会保持失败，不自动退回明文、放宽权限或解锁。Linux 可使用环境认证，暂无持久化 API key 系统后端；原 Windows 专属账号凭据不在本轮迁移，见[Deferred](../DEFERRED.md#模型接入协议与上下文候选)。保留配置备份时，其旧系统引用不会因换 key 被自动删除。

## Windows一次性维护

在工程根目录执行。两脚本默认只预览，增加`-Apply`才修改；实际操作前退出Clew及命令helper。不要在已搬迁的本机再次执行move。

```powershell
# 应用数据搬家：默认旧 LOCALAPPDATA/CodebaseAgent → USERPROFILE/.clew
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/move-data-root.ps1
# 核对预览后，在同一命令末尾增加 -Apply

# 旧模型接入重置：默认针对旧根 config.json
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/reset-model-access.ps1
# 核对预览后，在同一命令末尾增加 -Apply
```

move可用`-SourceRoot`和`-DestinationRoot`指定根，reset可用`-ConfigPath`指定配置。两项相互独立：

- move复制去掉models的新配置，保留其他设置；搬移settings及恢复副本、threads、logs、skills和两种全局规则。旧模型配置、账号记录、缓存及未列入白名单的条目留在源根。
- reset只移除所选配置的models，清理其限定备份/坏文件、模型sidecar、账号目录和事务残留，保留非模型字段及会话等数据。不删除系统Credential Manager条目或环境变量，不能称为彻底销毁所有秘密。

损坏JSON、目标同名、根互含或运行进程会阻止操作，不自动停进程或覆盖目标。根/祖先及普通数据树拒绝链接；仅skills内部绝对目录SymbolicLink可原样保留，不遍历目标，skills整目录要求同卷重命名，junction和相对链接仍拒绝。搬家逐项执行，中途失败可能已搬部分数据，按输出检查，不能盲目重跑覆盖或清空根。

move仅重定位配置`skills.extra_roots/disabled`中旧应用skills子树的路径，外部来源不变。历史Skill绝对身份保留原文，新根后续重新发现和授权；旧子方profile失效时需重新配置，不猜测映射。模型接入重置后通过`/configure`重新配置。
