# 2026-11-05 网络与公开资料检索

> 已验收专题摘要（traceback-only）。当前状态见 [STATUS](../../STATUS.md)，本页不自动启动后续功能。

用户在缺目标提示修正后明确确认“验证通过了”，要求重新盘点。按此前集中确认的范围，本专题功能验收通过并收口，没有范围内尚未处理的阻塞项。范围是命令出网基础及公开技术资料的搜索、指定URL正文、长内容续读/定位和来源引用；不是完整网络治理或浏览器平台。

## 对照盘点

| 目标 | 交付和证据 | 结论 |
| --- | --- | --- |
| 命令出网 | 宿主network由deny显式改allow；用户CBA实测TypeScript文档/GitHub API HTTP200和公开仓库git ls-remote成功 | 基础通路通过；不推广为依赖安装、私有认证或推送已测 |
| 搜索公开资料 | 匿名Parallel服务、官方rmcp客户端、web_search；真实搜索命中官方来源，返回可追溯URL | 通过 |
| 已知URL正文 | web_open取得官方文档及GitHub固定源码，源码与参考逐字核对；只接收服务有效全文结果 | 通过 |
| 长内容续读/定位 | 不可变Session文档、Unicode字符窗口和web_find；真实长文尾部、长单行/中文、跨Turn及模型闭环 | 通过 |
| 来源与完整性 | 最终URL引用、acquired_at、unknown、原始警告和本地窗口分开；用户转交反馈能正确说明其含义 | 通过；不保证任意站点全文完整或实时 |
| 内存与清理 | 完整正文仅Session内存，有界LRU，活动读固定；重建/重启/淘汰引用失效，父子隔离；普通摘录仍保留历史 | 按已确认方案通过，无磁盘缓存清理欠项 |
| 权限、取消和失败 | network deny零请求、取消迟到不安装、HTTP/SSE解析前8MiB、最终32KiB、逐URL错误、404及普通失败恢复 | 对应确定性/服务专项通过；不表示所有异常组合穷举 |
| 应用交付 | 父子/恢复装配、三语、两次轻量复核、Windows debug安装及哈希核对 | 通过；用户已确认实际验证 |
| 缺提取目标提示 | 先真实复现，再由适配器补固定完整页面目标，不增加模型参数或过滤警告；同页全文尾部与提示回归通过 | 修正并验收 |

技术证据和各批次实际测试数见[交付记录](../2026-11-05-web-retrieval-delivery.md)及[P0](../2026-11-05-web-retrieval-p0.md)，不重复执行代码测试。代码交付为本地`6f818f5`、属性保留修正`a0cfeb1`及反馈修正`4c38971`。已接受稳定行为归[规则](../../../capabilities/web-retrieval.md#行为规则)，当前能力/回归入口归[能力说明](../../../capabilities/web-retrieval.md)。

## 保留边界

- 服务依赖、匿名限额、unknown完整性与acquired_at是现行能力边界，不是尚未实现的功能；用户后续将改善这些边界的候选登记为[服务质量、额度与来源完整性增强](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络服务质量额度与来源完整性增强)。
- Mac及更多模型的真实使用没有被本次Windows/gpt-6.1-sol样本统一验收；用户后续登记的[跨平台、跨模型与异常专项验证](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络跨平台跨模型与异常专项验证)只在对应条件下补证据，不把未运行平台测试包装成已通过。
- 登录私有内容、Cookie/验证码/浏览器交互、PDF等专门解析、完整动态页面、强制代理/域名审批、通用MCP平台、多服务切换及持久网页缓存不在本轮范围，不作为收口欠账；用户后续已将它们登记为[能力扩展候选](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#网络后续能力扩展)，并非要求整包实现。
- Skills/world state S22-D仍是独立Deferred。网络通过不启动它，也不替代用量持久化等兄弟主题的待验收。

原[实施计划](../web-retrieval/implementation-plan.md)、[初轮探索](../web-retrieval/2026-11-05-network-exploration.md)、[固定版本比较](../web-retrieval/2026-11-05-web-retrieval-comparison.md)保留当时取舍，不再作为待执行队列。
