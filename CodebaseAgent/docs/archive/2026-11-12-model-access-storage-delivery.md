# 2026-11-12 模型存储与应用根调整

## 接受范围与实现

用户确认[原渐进计划](model-access-storage-plan.md)，要求连续按工作节奏推进，不兼容旧模型格式；模型残留由用户清理重配，Agent单独搬迁其他保留数据。S0边界走查后分开实现S1模型存储、S2默认根、S3维护脚本，S1/S2集中轻量复核无阻塞。

- `model_memory`保留内存聚合，磁盘state只含salt/preferences/last_selection，cache只含catalogs。ConfigStore对两个文件独立比较版本，共用配置锁和主配置版本，不读旧model-memory。
- 管理owner分别恢复与提交，目录刷新先确保salt已保存；缓存坏/缺失不丢用户状态。Custom删除后的辅助清理分别重试，主配置删除成功不回滚为旧服务。三语提示明确可能部分保存/清理。
- LocalDataRoot直接使用Windows USERPROFILE或Unix HOME下`.cba`，不探测旧平台根。CLI fixture随之隔离；日志fixture改为当前支持的托管Thread ID恢复入口，修正已退役路径参数导致测试提前退出的问题。
- 独立PowerShell脚本默认预览，`-Apply`才修改。move保留非models配置和指定数据；reset只去models及白名单残留，不扫描系统凭据。全局override规则同样保留。

真实预览发现应用skills含共享目录符号链接，补充同卷整目录重命名：仅允许skills内部绝对目录SymbolicLink，不进入目标；根/祖先、junction、相对链接及其他树链接仍拒绝。隔离fixture证明链接字符串与目标内容不变。

## 验证快照

新文件名先观察旧路径红灯，再实现并通过；库目录根4项通过。最终Windows库回归495通过，主程序778通过/21忽略，cli_views 19通过，logging_cli 5通过。Windows子进程停止用例在沙箱内返回stopping，宿主权限单项及完整库复跑均通过；不修改无关执行逻辑。

PowerShell 5.1夹具覆盖预览无变更、非模型字段保留/模型排除、坏JSON拒绝、同名冲突、嵌套根、运行进程拒绝、junction/相对链接拒绝、绝对技能链接原样搬移和重复执行无覆盖。创建符号链接需宿主权限，隔离夹具在该权限下通过。`cargo fmt --all -- --check`及`git diff --check`通过。

## 本机交付结果

标准`scripts/dev-install.ps1 -NoPathUpdate`完成debug编译并替换安装；安装程序与构建产物SHA-256均为`5EEB24577F5B2DAA116E89C11D1E132304BDEF956A5782337C426AC84DC7CBDF`。

实际执行move脚本，将旧Windows应用根的settings、threads、logs、skills搬到用户主目录`.cba`；复制去除models的配置，保留5个非模型顶层字段。迁移前后419个文件/链接指纹一致（普通文件SHA-256、符号链接类型及目标字符串）。未重写历史日志。旧模型配置、备份、账号和model-memory仍在旧根，真实模型残留清理未执行；旧settings锁也保留为未列入搬迁的残留。

用户手动清理前先退出CBA，在工程目录执行：

```powershell
# 只预览
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/reset-model-access.ps1
# 确认预览后执行；默认针对旧 LOCALAPPDATA/CodebaseAgent/config.json
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/reset-model-access.ps1 -Apply
```

脚本保留旧配置非models字段，不删除新根或会话，也不删除Credential Manager条目和环境变量。重新启动已安装版本后通过`/configure`重配模型接入。

## 保留边界

数据搬家逐项执行，不承诺整个根的原子回滚；中途失败按脚本输出处理，不盲目重跑覆盖目标。历史JSONL/sidecar不改写，旧Skill绝对身份继续作为历史事实，新根后续重新发现和授权。旧子方历史中的旧profile可能无法解析，不猜测映射到用户新接入。

实际构建、安装、迁移与进程证据限Windows。macOS/Linux仅修改默认根及条件编译测试，没有验证本机运行，也没有新增受保护凭据后端。模型接入需用户重新配置，真实服务和终端体验不以离线回归代替。

## 用户验收与收口

2026-11-12用户明确“通过”，要求治理文档后推送。本轮state/cache拆分、默认`.cba`根及保留数据搬迁按已交付范围验收关闭；不再要求重复体验。不据此推断用户已执行旧模型清理命令，也不扩大为macOS/Linux认证保存、全部模型质量或其他专题理解复核完成。

原计划和固定OpenCode调研归Archive，现行保存位置与维护操作由[本地数据指南](../guides/local-data.md)承接，测试步骤由[模型测试指南](../guides/model-service-testing.md)承接。受保护凭据的非Windows后端继续按[延期条件](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#非windows受保护凭据后端)处理，不构成本轮欠项。
