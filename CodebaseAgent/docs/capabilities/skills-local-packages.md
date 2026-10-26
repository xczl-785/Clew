# Skills 本地包基础能力

本页描述已经实现的库能力，不表示生产会话已经能使用 Skills。目标行为见[契约](../contracts/SKILLS_CONTRACT.md)，阶段和下一步只见 [STATUS](../STATUS.md)。

## 入口与职责

`skills::discover_roots` 接收 RepositoryBinding、发现目录、用户目录、LocalDataRoot 与额外根，推导用户/应用/绑定仓库祖先链内的来源，不创建目录；`LocalDataRoot::skills_dir` 统一派生应用目录。

`SkillCatalog::discover` 在条目、深度、候选数和诊断上限内发现包，以规范化 SKILL.md 身份去重。坏包隔离，同名包并存，结果区分完整与不完整。`select_name` 在清单不完整时拒绝判断唯一性；`select_path` 可以在已发现身份中精确选择。禁用和仅显式策略分别处理。

`read_main` 沿发现入口重新读取，复验身份、元信息和当前包策略，返回当前实际文本，不冻结版本。`read_resource` 先复验包，再按包相对路径读取有界文本范围；绝对路径、父目录穿越和包外链接均拒绝。规范化包目录链接可作为获准包入口，包内链接不能扩大范围。

正文和策略各默认最多 64 KiB，引用文件最多 1 MiB、单次正文输出最多 32 KiB/200 行；清单默认最多 512 项且模型候选 JSON 最多 64 KiB。所有数值由 `SkillLimits` 明确提供。实际工具结果包装还需在接入阶段计入最终序列化上限，不能把这里的文本上限当作完整 Tool Output 上限。

## 验证与限制

2026-10-26：先运行缺失实现测试得到预期失败，再实现；`cargo test --offline --lib skills::` 的 20 项测试通过。随后 `cargo test --offline --lib --test repository_tools --test model_tool_specs` 共 224 项通过（209 库测试含新增 20 项，12 仓库工具及 3 工具接口测试）。Windows junction 包入口与包内逃逸测试在本机实际执行通过；Unix 文件符号链接测试仅在对应平台编译执行，本机未验证。

`rustfmt --edition 2024 src/skills/mod.rs src/local_data_root.rs` 已执行（包含 Skills 子模块），`cargo fmt --package codebase-agent -- --config skip_children=true --check` 通过。普通 `cargo clippy --offline --lib` 完成，新增模块无告警；严格 `-D warnings` 被 6 项原有告警阻挡，涉及 model_sampling、system_language、生成 messages、subagents 和 tools/execution。未修复无关基线，不声明严格门禁通过。

当前未接入 CLI 配置、模型工具声明、Turn 显式输入、使用清单持久化、压缩、子 Agent 或 TUI。这里的同步读取需要后续通过既有受监督工具执行层运行；取消检查拒绝接纳迟到结果，不保证立即中止宿主 I/O。普通本地文件系统非对抗性并发变化的安全假设与现有仓库读取一致，未实现防恶意路径替换的目录句柄能力。

YAML 采用 `serde_yaml_ng 0.10.0`，新增依赖及其 `unsafe-libyaml 0.2.11` 已锁定；不手写 YAML 子集。[解析器文档](https://docs.rs/serde_yaml_ng/0.10.0/serde_yaml_ng/)只作为使用依据，不作为包策略或工程契约的事实所有者。
