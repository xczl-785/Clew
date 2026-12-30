# 模型存储拆分与应用目录迁移历史计划

本计划已实施，用户于2026-11-12确认通过；以下保留原边界、固定版本调研和S0–S4切片供追溯，不再作为待做入口。现行操作见[本地数据指南](../guides/local-data.md)，验证与验收见[交付记录](2026-11-12-model-access-storage-delivery.md#用户验收与收口)。

## 目标与确认范围

用户已确认：模型状态与目录缓存直接采用新文件，不兼容旧model-memory；默认应用根改为用户主目录下的`.cba`。模型接入清理后重新配置，其他保留数据单独搬迁，这是两项独立操作。

当前阶段及门禁只看[STATUS](../STATUS.md)。稳定行为归[模型服务规则](../../capabilities/model-services.md#行为规则)，职责归[模型接入架构](../architecture/model-access.md)。已验收的断开/删除语义保持，见[历史交付](2026-11-09-model-access-lifecycle-delivery.md)。多窗口、MCP、安装分发和跨平台凭据后端不在本轮范围。

## 实施前基线与问题

旧应用根为Windows `%LOCALAPPDATA%/CodebaseAgent`、macOS `~/Library/Application Support/CodebaseAgent`、Linux XDG data下的`codebase-agent`。旧`<配置文件>.model-memory.json`混合随机盐、用户选择/思考偏好和可重建目录，整份损坏或清理可能连带丢失工作状态。

`config.json`还包含权限、项目规则、技能、工具、子Agent等设置，不能整份当模型残留删除。`.bak`复制配置字节，`.rejected`原样保留坏内容，两者均非脱敏导出，也不代表完整账号、偏好或会话备份。

Windows API key由Credential Manager保存，配置持引用；ChatGPT账号记录在配置旁`.siwc/`内由DPAPI保护。非Windows本地保护后端尚未实现，环境API认证仍可使用。移动目录不能解决凭据的跨平台保存。

## OpenCode参考与取舍

2026-11-12核对OpenCode V2固定提交[`101776024cc69bafb3f9dc90027ab4d1eab40a2a`](https://github.com/anomalyco/opencode/tree/101776024cc69bafb3f9dc90027ab4d1eab40a2a)，不将V1的auth.json布局当作当前实现。

| 参考事实 | CBA取舍 |
| --- | --- |
| [目录根](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/util/src/global-roots.ts)区分config/data/cache/state，Windows也采用XDG风格 | 借鉴数据分类；按用户选择集中到`.cba`，用文件职责区分 |
| [配置发现](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/config/discovery.ts)支持全局、项目及受管来源 | 保留CBA唯一选定配置及`--config`隔离，不增加多层合并 |
| [凭据表](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/credential/sql.ts)将API key/OAuth保存至SQLite，通常在data根`opencode.db` | 不引入数据库，不将Windows保护改成明文JSON/SQLite |
| [数据库打开](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/database/database.ts)为POSIX数据库及已有WAL/SHM收紧到0600，Windows继承用户目录ACL | 所查SQLite路径没有系统钥匙串或应用加密步骤；统一保存不等于系统凭据保护 |
| [models.dev](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/models-dev.ts)目录使用数据库KV缓存 | 可否清理取决于数据职责，不取决于目录名 |
| [账号删除](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/credential.ts)可激活另一账号，环境来源独立 | 保留CBA显式认证源与已验收断开规则 |

OpenCode[旧凭据导入](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/database/migration/20260805200742_import_legacy_credentials.ts)本身不删除旧auth.json，不能作为彻底销毁秘密副本的依据。[XDG规范](https://specifications.freedesktop.org/basedir/latest/)有助于分类，本轮不按其拆成多个平台目录。

## 接受的设计

### A：直接分开模型状态与缓存

| 类别 | 新保存位置 | 规则 |
| --- | --- | --- |
| 接入与其他配置 | 默认`~/.cba/config.json`，或显式`--config` | ConfigStore拥有版本、锁、备份恢复和仓库写保护 |
| 模型工作状态 | `<配置文件>.model-state.json` | 独占salt、preferences、last_selection；清缓存不改状态和salt |
| 模型目录缓存 | `<配置文件>.model-cache.json` | 只保存catalogs及已计算scope；损坏可重建，不另造salt |
| API密钥 | 现有Windows Credential Manager或显式环境来源 | 不扫描删除可能共享的系统引用；不增加跨平台后端 |
| ChatGPT账号 | 所选配置旁`.siwc/`内DPAPI记录 | 不复制旧账号到新默认根，用户重新连接 |

旧model-memory不读取、不转换、不双写、不建迁移标记。内存仍用ModelMemory聚合，磁盘序列化明确分开State/Cache，不增加通用存储注册器。状态缺失或损坏时不复用失去身份基础的旧目录；缓存缺失或损坏不丢用户状态。

ConfigStore分别读取和比较两份文件版本，复用配置锁与路径保护。配置、状态、缓存不是跨文件原子事务：Custom配置删除成功后辅助清理失败，报告部分结果；重新加载只重试目标接入，不覆盖其他接入，不恢复已删服务。SDK断开、活动Turn快照与下一Turn解析保持原规则。

### B：统一默认应用根

| 平台 | 默认根 |
| --- | --- |
| Windows | `%USERPROFILE%/.cba` |
| macOS / Linux | `$HOME/.cba` |

LocalDataRoot只解析新根，运行时不探测或回退旧平台目录。HOME/USERPROFILE缺失按现有约定报错。settings、threads、logs、skills和全局规则跟随新根，应用数据写保护随注入路径生效。`--config`只选择配置，不改变整个应用根；程序和MXC helper安装位置保持。

### C：清理与搬家分别执行

| 操作 | 保留/搬移 | 清除/排除 |
| --- | --- | --- |
| 旧模型接入重置 | 原配置非models字段、settings、threads、logs、skills、全局规则 | models、指定配置备份/坏文件、旧model-memory、新state/cache、账号记录和限定事务残留 |
| 应用数据搬家 | 无models的新配置、settings及恢复副本、threads及sidecar、logs、skills、AGENTS.md/AGENTS.override.md | 模型绑定、资料、账号和锁不搬，未知条目留在源根 |

脚本默认预览，只有`-Apply`才修改。搬家先准备不含models的目标配置，再移动白名单数据，源配置保留给用户清理。损坏JSON拒绝处理，不删除整个配置。目标同名、根互含、根/祖先链接或运行中的CBA拒绝操作；不停止进程，不清空整个根。实际技能同步使用绝对目录符号链接，因此仅skills子树允许这类链接，遍历不进入目标，整目录同卷重命名；联接、相对链接及其他树的链接仍拒绝。跨卷skills搬移不在脚本范围。

仅重定位配置`skills.extra_roots/disabled`中位于旧应用skills子树的绝对路径，外部来源不变。会话树和sidecar原字节搬移，不重写JSONL或建旧路径别名。历史Skill旧绝对身份保留，新根后续发现取得新身份，不承诺所有旧路径继续可用。

清理脚本交用户执行，Agent不自动执行真实模型清理。Credential Manager条目与环境变量不在脚本范围；旧备份可能持共享引用，清文件不代表彻底销毁所有秘密。

## 渐进切片与验证

| 切片 | 交付 | 完成证据 |
| --- | --- | --- |
| S0：边界收敛 | 新格式、新根、清理/搬移分开 | 正常、损坏、部分失败和旧数据场景走查 |
| S1：模型存储 | state/cache独立序列化、提交及精确删除重试 | 旧文件忽略；缓存坏/缺失保留state；冲突和路径保护；部分清理重试 |
| S2：默认根 | HOME/USERPROFILE下`.cba`，更新隔离CLI fixture | 旧平台变量不改变根；路径查询无副作用；配置、日志、会话入口验证 |
| S3：维护脚本 | `reset-model-access.ps1`、`move-data-root.ps1` | 隔离fixture覆盖字段保留、模型排除、无覆盖、坏JSON、路径/进程边界和重跑 |
| S4：集成交付 | 轻量复核、回归、标准构建安装、保留数据搬迁 | 安装哈希一致；搬移完整性；交付用户清理命令；状态和提交推送 |

S1/S2后集中轻量复核职责、身份和路径边界，再验证S3并交付S4。已确认范围内连续推进。实际迁移遇到运行进程或目标冲突时保留数据并报告，不为闭环停止进程或覆盖目标。

平台根有条件编译和注入环境测试；实际构建、进程及搬移证据限Windows，不扩大为macOS/Linux凭据保存已实现。技术交付与用户体验、理解复核分开记录。
