# 编辑完整度：Delete与Move技术交付

2026-11-03。用户确认[四项后续方案](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/coding-followups-plan.md)后，第一批补齐删除与移动；当前进度见[STATUS](../STATUS.md)，现行行为见[编辑规则](../../capabilities/coding-edits.md#行为规则)。008保持原收口，不借此扩大其历史验收范围。

## 交付与Codex对照

复用`coding-patch`现成Delete和Move算法，宿主新增受控单文件删除；完整准入检查移动源与目标，应用前复验同对象关系。单次/累计delta沿现成算法；成功Move的实际路径同时展示源和目标，执行前摘要也识别Move to。

固定对照Codex`59cd242d5ea7464c8450b9f50a802ffdba0a7407`：普通Delete、Update带Move、目标覆盖、先写后删及部分失败结果均沿其机制。CBA继续限仓库相对路径、UTF-8文本、既有文件大小及对象限制；额外拒绝同路径/同对象Move和Windows仅大小写改名，避免现成写后删流程删除自身。Windows ordinal忽略大小写预检覆盖尚不存在的名称，现存路径canonicalize检查别名；每hunk前复验处理前缀新建对象，不承诺对抗性路径替换保护。

引擎按hunk调用并聚合delta，仍共享同一Call权限快照、取消及读取预算。源删除失败后，保留目标的已写delta；回读验证源未改变不会清除原I/O错误。无事务或自动回滚。changed_count继续是delta条目数，Move实际路径数可以比它大。

## 验证与安装

- 测试先行：新成功/累计/权限/Windows锁测试在旧实现中因UnsupportedPatchOperation失败；移动摘要测试先证明目标路径遗漏。
- `cargo test --offline --test coding_tools`：18通过，1项已有原生MXC组合测试未运行。包含真实Windows源文件删除锁：目标写入成功、源保留、失败结果与精确累计一致；同对象及大小写别名在完整预检拒绝，无文件丢失。
- `cargo test --offline --lib`：282通过，包含访问层删除、权限、目录不递归及既有持久化/取消回归。
- `cargo test --offline --bin codebase-agent patch_details`：6通过，含三语删除/移动差异展示。
- `cargo test --offline -p coding-patch`：33通过；仓库工具18项及model_tool_specs 3项通过。合计360通过、0失败、1项声明忽略。
- `cargo fmt --all -- --check`、`git diff --check`通过。局部独立只读复核未发现具体缺陷。
- 按`scripts/dev-install.ps1 -NoPathUpdate`完成日常debug构建安装；没有调用外部模型、清理用户文件或修改日常权限配置。

以上是技术交付与确定性/真实文件I/O证据，未声称用户已体验新Delete/Move或终端视觉已验收。目录递归、二进制、同对象重命名、整体审阅、长命令及多Agent集成不属于本批已交付范围。
