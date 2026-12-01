# 系统内置 Skills：来源与验证边界

本专题只交付包的打包、发现及按需读取架子，不扩展 Agent 权限或 GUI 选择协议。`cba-docs` 仅为372字节文档入口占位，使用正文等待用户另行商议。稳定行为见[Skills契约](../../contracts/SKILLS_CONTRACT.md#系统内置包)，当前接线见[能力文档](../skills-local-packages.md)。

## 对照来源与取舍

2026-12-01 核对本机 Codex checkout，固定 SHA `89461ea6833832b0551ce24ee32205824d5c108d`：

- [`codex-rs/skills/src/lib.rs`](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/skills/src/lib.rs)：内嵌样本、应用根 `skills/.system`、内容指纹及缓存安装。
- [`codex-rs/ext/skills/src/host_roots.rs`](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/ext/skills/src/host_roots.rs) 与 [`loader/host_merge.rs`](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/ext/skills/src/loader/host_merge.rs)：独立System来源、规范路径去重、不同同名资源并列，而非按名称覆盖。
- [`host_service.rs`](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/ext/skills/src/host_service.rs)：系统包安装失败沿诊断处理。
- [官方Skills说明](https://developers.openai.com/codex/skills/)（读取时跳转至[Build skills](https://learn.chatgpt.com/docs/build-skills)）：先提供名称、描述及位置，实际选用才读取正文；同名方法不自动合并。

CBA沿用共同语义，不移植OpenAI独有包、插件或策略；只用已有`ring`与标准库，无新依赖。当前只有一个文件，采用显式清单和`include_bytes!`，不引入通用目录打包器。缓存以所有权marker、OS锁和完整暂存目录限定覆盖范围，不复制上游先清空目录再安装的顺序。

## 共同入口与安装

1. `main.rs → application_host::StartupSession → SessionFactory` 是CLI/TUI共同启动路径；`app_server.rs`也复用StartupSession。`SkillEnvironment::session`和`SessionFactory::workspace_skills`推导同一来源。
2. `SkillCatalog::discover → system::install_at → 原有包扫描`是实际初始化点；仅构造SkillsSession或推导roots不写盘。主会话、恢复、子方和Desktop `desktop-data`的skills查询都进入此处。
3. `assets/system-skills/cba-docs/SKILL.md`随Rust二进制分发。现有CLI安装脚本和`desktop/scripts/sidecar.mjs`打包同一Rust产物，无额外联网步骤。macOS/Linux运行位置为`$HOME/.cba/skills/.system/cba-docs/SKILL.md`，Windows为`%USERPROFILE%\.cba\skills\.system\cba-docs\SKILL.md`。

当前迭代顺序为：核对上游及已有Skills边界 → 内置包和独立System来源 → 验证共享入口、同名、故障隔离和懒加载 → feature推送供讨论正文。本专题不自动合主线，不安装或重启用户的验收客户端。

## 验证记录（2026-12-01）

在macOS临时feature工作区及干净测试home验证，不读取真实用户配置或调用付费模型：

- 核心Skills库回归：63项通过，含内置包发现、正文不提前注入、并发初始化、重启不改mtime、版本/缺失恢复、同名与按路径禁用、无权限/非本程序所有目录隔离和链接拒绝。
- `tests/system_skills.rs`：用确定性ScriptedModel驱动实际Agent/read_skill/JSONL链路。首个模型请求只有目录元数据；真正read_skill后才出现正文工具事实，后续Turn不额外读取；恢复保留既有历史。另一用例验证Desktop现有文字提交`$cba-docs`会加载正文。这不是实际供应商模型自主选择效果验收。
- SessionFactory测试覆盖workspace候选、正式会话、重开及子方；Desktop投影测试覆盖只返回元数据及同名来源并列。
- 真实Rust `desktop-data`进程在干净HOME启动两次，均返回唯一`source=system`、enabled=true、complete=true、diagnosticCount=0；未建立外部`.agents`，缓存文件372字节且第二次mtime不变。
- Desktop类型检查、Extensions格式检查和shell测试已执行；GUI只新增来源标签，没有变更布局。

同步最新`master`（`4d76003`）后，在隔离target最终执行：

| 命令（工程根目录） | 结果 |
| --- | --- |
| `cargo test --offline --lib skills::` | 63通过 |
| `cargo test --offline --test system_skills --test skills_runtime --test skills_compaction --test skills_sync --test skills_sync_lifecycle -- --test-threads=1` | 22通过 |
| `cargo test --offline --bin codebase-agent system_skills_share` | 1通过 |
| `cargo test --offline --bin codebase-agent desktop_extensions::tests` | 3通过，默认并发 |
| `cargo test --offline --bin codebase-agent tui::skill_popup` | 6通过 |
| `cargo test --offline --test system_skills` | 2通过，默认并发复测 |
| `cargo fmt --all -- --check`及`git diff --check` | 通过 |
| Desktop的`npm run typecheck`、`prettier --check src/renderer/Extensions.tsx`、`npm run test:shell` | 通过；shell 23通过 |

仍有既有凭据、剪贴板及SIWC测试代码dead-code警告，本专题未改无关代码。本页不把源代码存在、编译或共用Factory等同于各端人工验收。

### 验证限制

- 未在真实GUI窗口点选、真实TUI交互或Windows真机上验收；未制作新的安装包。CLI/TUI/App-server共同装配经源码及Factory运行验证，GUI数据入口经真实独立进程验证。
- Desktop仍只传普通`$name`；同名时展示来源并禁止歧义快捷插入，不宣称GUI已拥有TUI的规范路径身份绑定。底层`read_skill`精确身份和TUI候选保持可用，裸名称不能乱选。
- 既有`skills_sync_lifecycle`测试以时间戳命名临时目录，在本机并行运行有夹具碰撞；复核采用单线程，不改无关测试。Desktop本组夹具增加唯一序号以隔离本次新增的并行用例。
- 两工作区共享Cargo target曾导致本包不同分支产物混用；最终验证使用任务专属临时target，并用本地APFS写时复制复用依赖。混用导致的编译失败/零测试不作为代码验收结果。
