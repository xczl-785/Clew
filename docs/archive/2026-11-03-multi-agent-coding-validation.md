# 多Agent编码与集成：验证及上下文修复

2026-11-03。用户延期整体审阅后启动第4项，沿[后续方案](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/coding-followups-plan.md)用既有协作、编辑和命令链路验证分工与集成。现行行为见[协作规则](../../capabilities/subagents.md#行为规则)，当前状态见[STATUS](../STATUS.md)。

## 发现与修复

真实应用测试已跑通两个子方写入与父结果回流，却在持久差异归属断言失败：子get_turn_diff的scope.thread_id是direct-library-call，未使用真实子身份。ChildTools没有覆盖prepare_in_context，默认退回无上下文prepare，导致编辑累计落在直接调用/Turn0，后续Turn也不能正确重置。

最小修复是ChildTools向repository_tools转交ToolCallContext，与父包装一致。managed命令与Coordination工具原已有独立转交路径，无须改协作协议、权限、持久格式或累计算法。新测试先观察到上述失败，修复后真实子Thread/Session/Turn、持久结果及followup第二Turn空差异均通过。轻量独立复核未发现其他丢上下文路径。

## 三层证据

| 入口 | 实际证明及限制 |
| --- | --- |
| `src/subagent_tools/coding_tests.rs` | 真实SubagentTools/SessionFactory/ChildTools及本地HTTP ProductionModel，两子请求同时gate、父list观察Running；两子实际apply_patch并各自查询Turn diff，父wait取得带来源结果后read_file，父累计为空。父子JSONL Call/Output配对、真实scope及同子followup新Turn空累计均核对。HTTP响应由测试脚本决定，不是外部真实模型决策验收 |
| `tests/multi_agent_patch_conflicts.rs`，3项 | 两个独立Agent/registry共享真实执行域，Barrier确保同一前像：A成功、B旧上下文PatchConflict且前方内容保留；B回读后新补丁成功。另有非重叠旧上下文都成功，以及相同宿主权限快照均拒绝readonly。该层不冒称验证生产spawn继承 |
| `src/subagent_tools/native_coding_tests.rs`，Windows显式原生 | 真实子方创建rates.json与calculate.ps1，父方MXC局部冒烟/字段检查通过，而真实组合因unit_price/unitPrice不一致退出7；父followup原子方修正后再次MXC检查退出0且total=12，两次均确认回收。局部检查覆盖有限，不代表模块已充分验证；此用例专门证明局部通过不等于组合通过 |

不同文件分工由任务策略表达，不是宿主强制文件归属。生产调度冲突后的新调用由脚本模型显式发起，不是自动排队/重试；修改来源只按实际Thread/Turn/Output说明，不提供全仓归属审计。

## 验证范围

- 应用subagent_tools定向：20通过，1项原生用例默认忽略；新增followup断言后该真实应用用例再次单独通过。
- 库层相关8组：coding_tools 18、command_skill_continuation 2、coordination_tools 2、multi_agent_patch_conflicts 3、subagent_creation 9、subagent_lifecycle 4、subagent_messaging 6、subagent_restoration 4，共48通过，1项既有原生Patch组合未运行。
- 原生父MXC组合链显式运行：1通过，覆盖局部检查0→组合7→followup→组合0、磁盘结果和回收；没有调用外部模型。
- 合计69项相关检查通过，0失败；并非全工程/全平台回归。格式化与差异/链接静态检查按交付执行，日常安装与提交状态由STATUS/Git记录。

最终`cargo fmt --all -- --check`、`git diff --check`及本批Markdown相对链接检查通过。按`scripts/dev-install.ps1 -NoPathUpdate`完成日常debug构建安装，构建与安装文件SHA-256一致：`6c6f186787489de35c4e3ef893ed8834af5c8b31994d7dfdcdcfa3a5de37ca9a`。

## 与Codex TUI对照及下一步

沿已核对固定源码59cd242d与官方Subagents说明：TUI支持委派、子线程查看和结果汇总，但不能由此推出任务锁、自动冲突解决或组合正确性保证。CBA本次已验证现有工具能承载这条流程，修复真实上下文丢失；未发现需要预建worktree、权限细分、文件锁或自动合并的证据，保持这些机制不新增。

本技术交付时点尚需真实模型体验及理解复核，不能用脚本模型代认。后续用户完成订单工具试用并明确收口，见[体验与收口记录](2026-11-03-multi-agent-coding-experience.md)；[试用指南](../guides/multi-agent-coding-testing.md)保留为可复用模板。整体审阅、stdin/PTY与SIWC根因等剩余状态由STATUS管理，不因本记录扩大覆盖。
