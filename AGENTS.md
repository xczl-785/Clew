# Clew Agent Instructions

## 项目定位

Clew是面向任意本地代码库、长期用于个人本地日常开发的通用编码 Agent。核心 Agent Harness 使用 Rust 实现；**TUI 与 Desktop 不分主副，同为本地 Rust `app-server` 控制面的表现层**，共享配置、历史、权限与工具执行域。详细目标与边界见 [docs/MISSION.md](docs/MISSION.md)。

## 开始工作

冷启动 Agent 按以下顺序进入任务，不默认全文读取所有文档：

1. 先读 [docs/STATUS.md](docs/STATUS.md)，确认当前主线状态、活跃专项与待验事项。
2. 按任务读取对应唯一事实来源：

| 当前任务 | 唯一事实来源 |
| --- | --- |
| 判断项目定位、范围或非目标 | [docs/MISSION.md](docs/MISSION.md) |
| 决定 UI 设计与交互是否先做 H5、以及如何复用和验证 | [界面原型先行策略](docs/guides/ui-prototyping-strategy.md)（基线复制实验、正式落地后同步、实验用完退出；按条件使用） |
| 实现、修改或评审可观察行为、工具、权限、协议、桌面/TUI | 先查[对应能力](capabilities/README.md)的行为规则，再核对涉及的[共享契约](docs/contracts/BEHAVIOR_CONTRACT.md) |
| 决定模块责任、类型归属或依赖方向 | [docs/architecture/ARCHITECTURE.md](docs/architecture/ARCHITECTURE.md) |
| 判断当前已实现能力、入口与回归影响面 | [capabilities/README.md](capabilities/README.md) |
| 登记或查找已决定做、尚未启动的工作 | [docs/planned/README.md](docs/planned/README.md)，按其中的转入、启动与收尾规则维护 |
| 评估延期主题或判断能否重开 | [docs/DEFERRED.md](docs/DEFERRED.md) |
| 回溯既往实现决策、取舍或收口记录 | [docs/archive/README.md](docs/archive/README.md)（仅作历史回溯，不代表当前状态） |
| 设计或检查测试夹具代码库 | [tests/fixtures/repositories/README.md](tests/fixtures/repositories/README.md) |
| 查找操作指南、排障或本地数据维护 | [docs/README.md](docs/README.md) |

## 不可越过的边界

- 仓库读取工具保持只读；命令在宿主有效权限及具体批准范围内执行，遵守[权限执行契约](docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，不得绕过准入、自动扩权或因沙箱失败静默普通执行；显式 Full Access 仍受统一监督。
- 仓库访问、工具输出、Call/Output 因果关系和证据要求遵守对应能力的行为规则和共享契约，不能为实现便利弱化。
- 只推进已确认范围，不批量生成无当前需求的骨架，不引入黑盒高层编排框架替代本工程控制面；长期只面向个人本地使用，不建设服务端/云端多租户。
- 不提交 API key、token、`.env` 或机器相关的绝对路径配置。
- 底层通用引擎与协议基础能力（模型接入、SSE 解析、终态与重试语义等）优先对齐业内成熟方案（官方协议、Codex、OpenCode 等），不自创独特底层设计或对抗式过度防御；差异化仅落在明确单独设计的产品特色上（见 [docs/MISSION.md](docs/MISSION.md)）。
- 外部仓库（如 Codex、OpenCode 等）只可作为只读参考；不得成为 workspace 成员、submodule 或源码依赖；确需复用第三方代码或资产时先核对许可证、NOTICE 与来源标注。

## 工作与验证方式

- Clew 的修改完成并通过必要验证后，直接提交并推送到当前交付分支，无需逐次确认（有明确暂缓或分支要求时按当次指示执行）。
- 日常开发交付构建使用 README 的[构建并安装主入口](README.md#构建并安装日常开发主入口)：Windows 为 `package-clew-tui.cmd`，macOS 为 `package-clew-tui.command`；底层 `scripts/package-tui.ps1 -Install` / `bash scripts/package-tui.sh --install` 默认构建 release、打包并调用本地归档安装器。普通 Cargo 测试/检查不覆盖本机安装；隔离验证使用 `-StageDir` / `--stage-dir` 或安装器的独立目标目录，不替换日常安装。
- 日常反复修改保留增量；独立一次性验收优先 `cargo audit-test` / `cargo audit-check` 携带原有定向参数。每个活跃工作树使用独立 target（不共享产品或测试二进制），只共享 Cargo 下载缓存；结项回收专属临时构建目录。行为代码变更应运行相关最小自动化测试并执行 `cargo fmt`；真实模型调用不能作为核心行为的唯一证据。
- 修改 Rust 公共类型（特别是 `app-server` wire）、桌面共享契约或 Cargo 构建配置时，补跑全目标检查：`cargo check --locked -p clew --all-targets`，以及 `desktop` 下 `npm run typecheck`。改变 wire 行为还需复跑对应 stdio/桌面夹具。
- 纯文档与 fixture 变更只做静态/链接检查，不为此额外运行 Cargo。

## 文档维护

- 任务或阶段交付、用户验收、延期项解决、方案替换或暂停时，按 [clew-docs-closeout](.agents/skills/clew-docs-closeout/SKILL.md) 收口本次文档。仅登记计划时直接更新计划清单。
- 各能力的入口、专属规则和回归范围由根目录 `capabilities/` 维护。多项能力共同遵守的约束只在 `docs/contracts/` 定义，各能力引用对应章节。
- 项目目标、架构、计划、进度、延期与历史材料按[文档导航](docs/README.md)归位。
- 不在 `AGENTS.md`、`README.md` 和稳定契约中复制当前进度；统一链接到唯一事实来源。

## Desktop UI 原语与样式

- 新界面及迁移改动复用 `desktop/src/renderer/ui/` 标准件、`styles/tokens.css` 语义 Token 与 `lucide-react` 图标；禁止新增裸 `select/dialog/details`、checkbox/radio、硬编码色值、业务局部 CSS 或补丁覆盖 CSS。`ui/` 本身也不豁免，常规弹窗走 Radix Dialog，持久分栏/顶层切换工作区走 `ui/Dialog` 的 `PersistentDialogSurface`；色值和层级数字只由 `styles/tokens.css` 定义。
- 修改渲染层后在 `desktop/` 执行 `npm run check:ui-boundaries`。渲染层仅 `styles/tokens.css` 与 `styles/index.css` 两份自有 CSS，第三方样式保持原入口；旧债已清零，不新增基线豁免。数据可视化 SVG 仅凭带原因的精确记录保留，不豁免文件。三个独立原生辅助 HTML 窗口不在本次 React 迁移范围。
