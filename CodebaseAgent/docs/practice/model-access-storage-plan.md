# 模型接入存储分类与整理方案

## 目标与边界

本方案补齐供应商断开、Custom删除专题中遗漏的存储讨论：配置、认证秘密、模型目录和用户工作状态分别是什么，应放在哪里，备份与清理分别影响什么。供用户集中确认取舍，也作为后续实现入口。

用户已要求调查OpenCode、收敛建议并形成文档；尚未确认具体迁移和凭据方案。本文中的目标布局及切片是推荐，不是现行能力。当前阶段与启动门禁只看[STATUS](../STATUS.md)。现行行为仍归[模型服务契约](../contracts/MODEL_SERVICE_CONTRACT.md)，职责归[模型接入架构](../architecture/model-access.md)。已验收的断开/删除专题见[历史方案](../archive/model-access-lifecycle-plan.md)及[交付记录](../archive/2026-11-09-model-access-lifecycle-delivery.md)。

本轮只读核对源码和公开资料，未读取用户真实配置、凭据、会话内容，未运行真实模型、迁移数据或修改实现。多窗口Subagent生命周期、MCP生命周期、安装分发不属于本方案。

## 当前布局与实际问题

默认应用根由[LocalDataRoot](../../src/local_data_root.rs)拥有：Windows为`%LOCALAPPDATA%/CodebaseAgent`，macOS为`~/Library/Application Support/CodebaseAgent`，Linux为`$XDG_DATA_HOME/codebase-agent`，缺省回退`~/.local/share/codebase-agent`。模型配置仍支持显式`--config <文件>`；会话、日志及其他全局设置不随该参数整体搬家。

| 数据类别 | 当前保存位置/所有者 | 清理与恢复含义 |
| --- | --- | --- |
| 模型接入设置 | 默认`config.json`；显式配置由ConfigStore独占选定文件 | service/profile、地址、预算、认证来源及引用；它是设置源，不是目录缓存 |
| 应用设置 | 应用根`settings.json` | 与所选模型配置独立，不因删除一个Custom而清空 |
| API key | Windows Credential Manager的`CodebaseAgent/<reference>`；环境认证读取指定变量 | 配置保存引用，不保存解析后的key；非Windows本地凭据后端尚未实现，可用环境认证 |
| ChatGPT登录记录 | 选定配置后缀`.siwc/`内的`<id>.siwc`，Windows DPAPI加密 | 包含登录令牌等账号记录；不是普通模型缓存，非Windows保护后端尚未实现 |
| 模型目录与工作记忆 | 选定配置后缀`.model-memory.json` | 同时包含`catalogs`、`preferences`和`last_selection`，不能整体宣称为可任意清除的缓存 |
| 配置恢复副本 | 选定配置后缀`.bak`、`.rejected` | 前者保存上一份有效配置，后者保留修复前坏内容；并不构成完整账号、偏好或会话备份 |
| 锁与临时文件 | 配置旁`.lock`、`.tmp`及辅助临时路径 | 属于存储事务，不是用户配置或长期备份 |
| 会话与日志 | 应用根`threads/`、`logs/` | 不属于某个service，删除接入不删除这些事实 |

源码入口：[ConfigStore](../../src/config_store.rs)、[模型记忆](../../src/model_memory.rs)、[API凭据](../../src/credentials.rs)、[账号目录](../../src/siwc_management.rs)、[账号保护](../../src/siwc_auth/storage.rs)。配置及辅助路径已有仓库写入保护、规范路径和版本/锁检查；这不能替代数据分类，也不表示本轮已完成全平台路径审计。

需要处理的具体问题：

1. 模型目录可重建，最后选择与思考偏好是应跨重启保留的用户工作状态。目前整份model-memory损坏或重建会连带丢失后两项，清理边界不清晰。
2. API key与OAuth记录在Windows有保护，但跨平台认证保存尚未闭环。TUI能在某平台运行不代表本地认证保存功能已适配。
3. 用户复制配置文件、恢复`.bak`、清模型资料、断开供应商、删除Custom，涉及不同数据集合；需要明确各自承诺，避免把其中一个动作理解为完整迁移或彻底销毁。

## OpenCode参考与适用边界

核对日期2026-11-12，源码固定为OpenCode V2提交[`101776024cc69bafb3f9dc90027ab4d1eab40a2a`](https://github.com/anomalyco/opencode/tree/101776024cc69bafb3f9dc90027ab4d1eab40a2a)。以下不是V1的`auth.json`布局，也不构成对本机安装版本的判断。

| 参考事实 | 对CBA的意义 |
| --- | --- |
| [目录根](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/util/src/global-roots.ts)统一区分config/data/cache/state，默认使用XDG风格路径，Windows也沿用此规则 | 可以借鉴分类，但CBA已有的平台应用根无需仅为同名目录而迁移 |
| [配置发现](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/config/discovery.ts)区分全局、项目及受管来源 | 本轮不复制多层配置合并；继续保护CBA唯一选定配置和不同`--config`的来源隔离 |
| [凭据说明](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/services/site/src/docs/content/cli/providers.mdx)与[凭据表](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/credential/sql.ts)显示API key、OAuth令牌进入服务器SQLite，通常位于data根的`opencode.db` | 跨平台持久化可以统一，但不要求CBA引入数据库；也不意味着它与系统凭据保护等价 |
| [数据库打开](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/database/database.ts)为POSIX数据库及已有WAL/SHM收紧到0600，Windows依赖用户目录继承ACL | 所查原生SQLite路径直接保存凭据JSON，没有系统钥匙串或应用层加密步骤；不能把这种方案称为对CBA Windows保护方式的无损替换 |
| [models.dev目录](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/models-dev.ts)也通过数据库KV保存缓存 | 数据是否可丢弃由语义决定，不能仅凭是否位于cache目录判断；分文件是CBA的局部取舍 |
| [凭据删除](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/credential.ts)按账号ID移除，删除当前账号时可激活另一个账号；环境来源独立存在 | OpenCode的多账号删除不等于CBA单个接入断开，不能照搬其自动替换行为 |

旧`auth.json`由[迁移代码](https://github.com/anomalyco/opencode/blob/101776024cc69bafb3f9dc90027ab4d1eab40a2a/packages/core/src/database/migration/20260805200742_import_legacy_credentials.ts)读取导入；这份迁移本身不删除旧文件。因此，借鉴OpenCode不等于已有一套自动彻底清理所有秘密副本的规则。

[XDG规范](https://specifications.freedesktop.org/basedir/latest/)把配置、用户数据、持久状态、非必要缓存分别定义。它可以指导Linux目录演进，但没有证据表明仅把当前CBA文件移到另一目录就能解决上述清理问题。

## 推荐方案

### D1：先分离模型缓存与工作状态，保留来源隔离

建议采用以下目标布局；文件名待本方案确认，不提前写入现行契约：

| 类别 | 建议目标 | 规则 |
| --- | --- | --- |
| 接入配置 | 保留选定配置文件 | service/profile、默认模型与认证引用仍由ConfigStore拥有 |
| 工作状态 | `<配置文件>.model-state.json` | 保存最后有效选择及成功采用的思考偏好，独立读取和保护；清目录缓存不清它 |
| 目录缓存 | `<配置文件>.model-cache.json` | 保存目录、成功取得时间及作用域证据；缺失/损坏可丢弃重建，不把另一接入或旧认证目录当有效资料 |
| 认证秘密 | 暂保留现有后端及`.siwc/`位置 | 本切片不移动、导出、复制或物理删除秘密 |
| 恢复副本、线程、日志、全局设置 | 沿用原所有者 | 不因模型记忆拆分一并迁移 |

作用域计算所需的盐由新的工作状态文件唯一拥有，迁移沿用旧盐；目录缓存只保存已计算的scope及资料，不独立生成另一份盐。清目录缓存不更换状态盐，避免偏好和仍匹配的作用域因无关清理整体失效。

继续放在所选配置旁，是为了保持不同`--config`的隔离。当前scope还包含规范配置路径及带盐认证指纹；单纯把配置和辅助文件复制到另一个位置，不承诺沿用旧工作状态或目录证据。独立凭据引用也不保证跨机器可用。

这次不建设通用存储注册器、不引入SQLite、不增加任意目录选择器。若以后确有Linux桌面集成、系统缓存清理或集中备份需求，再考虑平台config/cache/state根及来源映射，届时需要显式迁移。

### D2：保留受保护凭据方向，跨平台后端单独落实

推荐保留Windows Credential Manager和DPAPI，不为了与OpenCode目录一致而自动降级成普通JSON/SQLite秘密存储。未来接入macOS/Linux时，优先核对其系统凭据设施能否承接现有认证接口和OAuth刷新；选库、可用性及无桌面环境的行为须另行验证。

当前非Windows继续如实保留环境API认证及账号保存限制，不把建议写成已支持。明确选择的认证源不可用时报告错误，不自动切换到明文存储。

可选方向是OpenCode式统一文件/数据库保存秘密：优点是跨平台实现和数据管理更直接，代价是改变现有秘密保护与搬迁语义。只有用户明确选择这种保护取舍后，才设计文件权限、锁、原子替换、已有受保护秘密迁移及备份范围；不与D1捆绑实施。

### D3：保留已验收的断开/删除规则，明确清理对象

| 动作 | 推荐保留/补齐的结果 |
| --- | --- |
| 清模型目录缓存 | 只清目录缓存，配置、凭据、最后选择、思考偏好和会话不受影响；本表定义边界，不自动新增UI按钮 |
| SDK断开 | 清认证绑定；不修改环境变量、不主动物理删除可能共享的系统凭据；保留已有模型资料和工作偏好，新轮按现行规则拒绝未连接接入 |
| 删除Custom | 配置提交删除service、关联profile和命中默认；分别精确清除该接入的目录缓存和工作状态，保留其他接入及历史 |
| 恢复配置`.bak` | 恢复设置与认证引用，不称为完整账号或工作状态恢复；后续运行和偏好仍按真实凭据及兼容scope校验，不重放旧后台操作 |
| 复制/导出配置 | 普通文件副本不包含Credential Manager中的key，不保证另一机器可连接；完整导入导出需要独立场景与授权 |
| 彻底清除凭据 | 本轮不新增此能力；须先明确共享引用、备份和远端撤销边界，不能把单个service删除当作可安全回收所有秘密的依据 |

`.bak`按原规则复制配置字节，`.rejected`原样保留坏文件；它们都不是经过脱敏的导出文件，不能统称为不含秘密或可公开分享。正式导出能力应另行定义筛选，而不是直接发送这些恢复副本。

拆分后仍不承诺配置、状态、缓存三份文件是一个原子事务。Custom配置删除已成功而辅助清理失败时，明确报告部分结果；重试只清目标接入，不覆盖其他实例新增的无关资料，也不因清理失败自动重新建立已删接入。

## 迁移与验证边界

推荐迁移顺序以工作状态为优先：

1. 新状态文件不存在且没有已完成迁移事实时，读取旧model-memory，校验结构及配置来源，提取状态与缓存；把原盐与指纹保留到新的对应所有者，不借迁移读取或导出真实秘密。
2. 先原子提交新的工作状态，成功后以新格式为读取权威；随后写目录缓存。缓存写入失败可重新取得，不回滚已经保存的工作状态。状态提交失败不报告迁移成功，保留旧文件供重试。
3. 完成切换后旧文件保留为迁移历史副本，不再自动导入；不能因新缓存缺失或新状态损坏又从旧文件复活已删除的选择。具体迁移识别、无旧文件首次安装及损坏提示沿现有版本/锁边界实现，并由测试固定。
4. 重复启动、另一实例和部分成功都不得覆盖已存在的有效新状态。建议不提供旧版本对新记忆格式的读取或双写兼容；旧版本后续写旧sidecar不触发再次导入，新旧版本间工作记忆不承诺同步。保留旧文件不是完整双向回滚能力；恢复旧程序仍须接受其只能看到迁移前工作记忆的限制。

这里的迁移建议尚未落地。实现必须使用临时目录和假认证，不把用户现有目录当验证夹具。

| 验证场景 | 必须得到的结果 |
| --- | --- |
| 只清缓存或缓存损坏 | 最后选择与思考偏好仍在，配置/凭据/会话不变 |
| 工作状态损坏 | 明确反馈；不以清缓存名义静默重置或重新导入过时数据 |
| 旧文件完整、缺失或损坏，迁移中断后重试 | 不覆盖新有效状态，不把部分写入报完整成功，不自动复活删除项 |
| 不同配置来源、配置搬家、认证换值 | 保留来源和scope边界，不串用资料；重新连接不泄露旧secret |
| Custom删除后任一辅助写入失败，随后并发修改并重试 | 删除事实真实，重试精确且不破坏无关资料 |
| 当前Turn中修改或断开接入 | 保持已验收的当前轮快照/下一新轮读取边界 |

## 待确认取舍与实施顺序

建议集中确认三项：

- **D1**：接受优先拆分模型工作状态与目录缓存，保留当前默认应用根和显式配置来源隔离。
- **D2**：接受继续采用受保护凭据方向，跨平台后端独立调研；若选择统一普通文件存储秘密，应明确改变保护取舍。
- **D3**：接受断开/删除沿用现行规则，本次补清理语义，不附带完整导入导出或彻底凭据回收。

确认后建议按两片推进：第一片完成状态/缓存分离、旧格式迁移与局部回归；第二片接通管理删除、部分失败重试及用户可见诊断，复核来源/生命周期一致性，再更新契约、架构、能力和日常安装。跨平台凭据后端不作为这两片的隐含承诺。

目录大迁移仅在明确平台集成或部署场景出现时重开；现有布局并无必须整体搬家的已证实阻塞。方案收口后按工程惯例归档，落地规则回到各主题唯一所有者，不将本文件长期作为第二份运行契约。
