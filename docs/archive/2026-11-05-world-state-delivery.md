# World State 机制交付与验证记录（2026-11-05）

本文保存本轮固定基线、实施及验证证据，不拥有当前阶段。当前状态只看[STATUS](../STATUS.md)；现行行为见[World State规则](../../capabilities/world-state.md#行为规则)，实现入口见[能力说明](../../capabilities/world-state.md)。用户验收与技术验证分别记录。

## 第一阶段：基线与旧路径

实施前差异仅为本专题已知文档，未覆盖其他来源工作；调研与计划提交为`7839066`。没有reset、clean或批量改写旧对话。源码参考为Codex `013972416711fafcc05fee618d42d22d1a4e3c7c`和DSH `619162c7f8a7f028e2e23f559ceef11822770f2d`，只读调查，未执行参考仓测试或复制实现。

初始定向基线：`model_tool_specs`3项、`project_instructions`9项、`run_command`3项通过，另7项原生辅助程序测试忽略。新增固定前缀迁移测试在旧实现上因权限文本仍拼入instructions而失败，迁移后同一测试通过。纯状态测试先写，最初红执行被并行新接口尚未接齐的编译错误阻塞；集成后6项通过，不把接口编译失败描述成行为红。

处置结果：动态权限拼接由专用宿主History条目接替；原网页、编辑与命令能力说明保留。完整权限路径加入状态比较，避免同数量规则换路径被漏判。项目规则和Skills目录原投影保留，未宣称已迁入。PreparedModelRequest、容量、权限执行、History及Thread store所有者不替换。

扩大测试发现既有`model_request_timing`未填写早已存在的`TurnError::Model.reason`字段；`git show HEAD`确认实施前已缺失，本轮仅补`reason: None`以恢复该验证入口。旧SIWC及工具测试按新增宿主条目和专用checkpoint调整精确序列与注入点，继续核验原生项内容和Call-before-effect。

## 实施与轻量复核

分区为environment、permissions、capabilities。基线从当前保留History的最后完整快照导出；不再维护可独立修改的第二份权威状态。新Step准备追加变化说明，不改写已存在前缀；无来源且没有基线时不发布空说明。来源暂不可观测的语义由来源负责；当前实际来源均为Session快照。

容量通过、取消检查通过、耐久接纳、运行态安装、普通模型采样沿同一候选推进。自动压缩将准备候选中的最新状态完整纳入replacement，checkpoint一次接受摘要、Skills线索、状态和待采样协作输入。管理式compact从耐久事实保留最新状态；恢复或下一Step再核对现场。

聚焦协议审查核对Chat独立system位置、Responses developer、原生Provider项及工具配对，不发现可达阻塞。生命周期审查核对同候选计量/落盘/安装、压缩后首请求、失败/取消/中断恢复及子方权限来源，不发现阻塞。发现并修正一处持久一致性缺口：结构合法但changed漏列snapshot变化的记录，写入和恢复均须拒绝；后续checkpoint不能掩盖此损坏。未为命名或假想扩展增加审核轮次。

## 验证与安装

功能提交为`b021b12`。原始本地验证日志位于忽略目录`.scratch/world-state-tests.log`、`.scratch/world-state-recheck.log`，不作为恢复或版本化事实来源。

- 全量`cargo test -j 1 --tests --no-fail-fast -- --test-threads=1`执行58个目标，初次1297通过、17失败、33忽略。13项本轮相关旧断言按宿主新载体、原生序列及新checkpoint适配，保留原功能要求。
- 随后重新执行6个受修复影响的目标：库389通过；应用625通过、18忽略；`responses_state`13通过；`run_command`3通过、7忽略；`skills_compaction`3通过；`skills_runtime`11通过。直接运行命令退出0；没有依赖日志重定向包装的退出状态推断测试成功。
- 按每个目标最后执行结果合计，覆盖集合为1310通过、4项既有CLI失败、33忽略；这不是一次全工程零失败声明。其余目标在全量运行中已通过，修正测试断言后未无故重复全部构建。
- 新增`world_state`集成5项和`world_state_lifecycle`4项通过，覆盖首次/无重复、撤回、固定重试、容量拒绝、失败恢复、自动及显式压缩、规则路径与网络变化、接纳前取消。库内还覆盖非法更新、半写/flush/sync、协议前缀和子方过滤。
- `cargo fmt --all -- --check`及`git diff --check`通过；变更文档本地链接目标检查通过。没有运行真实外部模型或额外原生沙箱专项，不以离线结果替代这些体验。

`scripts/dev-install.ps1 -NoPathUpdate`退出0，Windows debug应用与MXC helper按独立Cargo调用构建并替换日常安装，PATH未改。应用安装位置为`C:\Users\Admin\.cargo\bin\codebase-agent.exe`；构建产物与安装文件SHA-256一致：`67bf990f6cac1f580349b7773cd69fd945d977c1445254f52ac7ad9fc48cf738`。没有运行中的新旧实现切换开关。安装后尝试`--help`得到既有解析器“未知选项”，不将此非支持选项检查描述为成功的CLI体验验收。

一次默认并行扩大构建异常退出，编译进程报告`0xc0000409`；后续降低为`-j 1`重新执行，不将异常构建计为测试通过。

扩大回归中`cli_views`为9通过、4失败：`startup_workspace_uses_process_directory_or_explicit_relative_override`、`thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary`、`thread_create_show_and_resume_use_the_persisted_binding`、`unknown_profile_is_rejected_before_repository_or_thread_access`。失败分别涉及既有启动保护文案或受限环境的日志诊断stderr，与[前序交付记录](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/docs/archive/2026-11-05-recent-delivery-history.md#对话用量持久化与重启恢复2026-11-05)已登记的4项CLI边界一致。本轮不修改CLI行为或弱化其断言，不宣称全工程无失败。

## 用户验收边界

用户尚未验收。真实缓存命中取决于服务端，确定性前缀与消息检查不等于命中率承诺，也不等于模型已理解全部说明。没有新增实时权限切换功能；变化和取消等路径由可控宿主来源测试。Skills与项目规则迁移、字段级差异、存储优化和工具声明增量按对应Deferred管理，不随机制完成而自动完成。
