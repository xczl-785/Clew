# Current Status

本文只记录 Clew 主线交付、当前工作与待验状态，不取代[行为契约](contracts/BEHAVIOR_CONTRACT.md)或[能力索引](capabilities/README.md)。核对基线：2026-12-08（仓库已压扁并更名为 Clew，补齐独立 TUI 打包与安装/发版闭环）。后续提交以 Git 为准，以下不是分支准入或新任务授权。

## 当前交付边界

- 本批已同意实施的修复与能力已合入 `master`；本次只收拢文档与冗余分支，不新开功能。已结束的 `docs/cba-governance` 不再是活跃专项。
- **已合入不等于用户已验收。** 确定性测试、回环请求与 Mac 隔离验证只证明各自覆盖范围；Windows 原生界面、真实供应商与用户最终体验仍按下表核对。
- Desktop 与 TUI 共享本地 Rust 核心、配置、历史、凭据和权限语义；同一 Thread 保持单写者。验证不重启用户现有应用，不以文档治理触发全量构建或全量测试。
- 明确延期项和未决故障保留在 [DEFERRED.md](DEFERRED.md)。普通模型提前结束、子目录规则等不因本批技术交付而算作已实现。

## 已合主线与仍待确认

| 主题 | 已交付及证据入口 | 未覆盖 / 后续验收 |
| --- | --- | --- |
| 模型目录、有效能力与 Google 接入 | `829e3b7` 的公共资料层之后，`73dc4fb` / `9c5a54c` 已将工作模型的能力与真实 route 对齐，`14c49bf` 调整 Vertex GenerateContent 版本；服务接入/编辑弹窗、保存后刷新、24h TTL、API Key 动态目录及 ADC 接入见[模型服务](capabilities/model-services.md)。 | 真实 Vertex/ADC 权限、网络、模型可用性与 Windows 交互仍需实际场景验证；公共目录不是账号可调用清单。历史[错误观察](research/2026-12-07-error-handling-observations.md)不是已修复结论。 |
| 后台命令与工具结果（05、07b、09） | `65cbf6b` 的后台命令生命周期、按 ID 非消费回读，`3624c00` 的普通补丁回执/显式差异分离；见[命令能力](capabilities/restricted-commands.md)、[编辑能力](capabilities/coding-edits.md)。 | 已有回归不等于每个平台和模型都正确自主选择等待/回读。命令仍运行不代表模型轮次必然结束；界面按真实 Turn 状态展示。 |
| 子 Agent 与目录工具（06、07a） | `882cbae` 执行席位与驻留分离、同 ID 续派恢复；工作区外显式 cwd 不改变权限或绑定根。见[子 Agent](capabilities/subagents.md)、[仓库访问](capabilities/bounded-repository-access.md)。 | Mac 定向生命周期证据保留；Windows 原生与真实模型协作体验待验。 |
| 上下文压缩与项目规则 | 压缩保留窗口、用户/工具来源和独立计量已合；全局与项目规则新轮重读、轮内冻结、正常编辑追加替代版本。`1ba66bd` 已交付设置中的全局 AGENTS.md 编辑器。见[执行循环](capabilities/agent-runtime.md)、[项目规则契约](contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)。 | 不把回环请求保真当作真实供应商前缀缓存命中。子目录自动规则接纳仍延期，不等于新轮正文刷新未做。 |
| 会话输入、编辑与附图 | 行内编辑/分叉、Queue/Steer 投递已合；`33da721` 接入运行中图文/纯图，实际图片准入仍受当前模型及每轮预算约束。见[桌面能力](capabilities/desktop-local.md)、[输入契约](contracts/INTERFACE_CONTRACT.md)。 | Mac 自动化与回环已覆盖相应输入链；Windows 原生输入、剪贴板和用户体验待集中验收。 |
| 右侧工作区、浏览器与桌面结构 | `66064af` 项目行新对话与拖动扩大；`0be23d0` / `d1ae1cd` / `9d61082` 的 Canvas 截图资格、range/select 及有界滚轮，`546754a` 的截图夹具修正已合。桌面目录、输入持久化/投递和视口责任拆分见[桌面架构](architecture/desktop.md)。 | 截图已产生、已展示、已送达模型是不同事实；不承诺任意页面/控件。Mac 既有隔离证据不替代 Windows 焦点、窗口与真实视觉任务验收。 |
| 仓库产品化、更名与独立 TUI/Desktop 打包 | 已压扁仓库并归档移除 `PermissionSandboxLab`（tag `archive/permission-sandbox-lab`），全量更名为 `Clew` / `Clew Desktop`（数据根 `~/.clew`）；新增独立 TUI 打包（`scripts/package-tui.ps1`/`.sh`）、用户安装/更新脚本（`scripts/install.ps1`/`.sh`）及统一的 [TUI / Desktop 发布流程](../.github/workflows/release.yml)，Windows 本机打包、首次安装与重复更新实测通过。 | macOS Actions 实跑与 GitHub 仓库更名公开后的在线 `install.ps1`/`install.sh` 实测待验；新名 Clew Desktop 安装向导待验。 |

## 本地切片：Desktop 图片输入覆写

- 切片 2 已实现：模型设置读写 `imageInput`、Custom 创建及模型编辑表单三态选择器、非账号型 SDK 编辑入口；能力与证据见[模型服务 MS-008](capabilities/model-services.md#ms-008-provider配置与后台目录补全)。按本次用户要求未提交、未推送。
- 必要验证通过：`cargo fmt`、`cargo test --locked -p clew --bin clew model_setup`（5 项）、`cargo check --locked -p clew --all-targets`、Desktop typecheck/build；图片字段的主进程定向测试通过。Rust 检查仍有非本片的 unused/dead-code 告警。
- 附加检查未全绿：主进程完整模型设置测试 9/10，通过图片字段用例，但账号断开确认文案断言不符；设置界面组件脚本通过 SDK 回填、新建默认和简/繁/英图片选项断言，之后在无关 MCP 隐藏元素等待处失败。未修改这两处范围外逻辑；未进行真实供应商调用或原生 Electron 人工验收。

## 接下来从哪里继续

- H5 入口已按用户纠偏改为“预览基线＋一次性需求实验”：`npm run preview:experiment -- create <name>` 复制当前源码和 fixture，`npm run preview -- --experiment <name>` 独立运行（默认 4177），结束后可 `discard <name>` 删除指定实验。策略与命令见[预览说明](../desktop/preview/README.md)。实验不修改正式源码、不反向覆盖基线；正式落地后重建并核对基线与 fixture。基线和实验各 11 项浏览器检查、类型检查与构建通过；已验证副本修改隔离、重复创建/越界名称拒绝和指定目录删除，临时验收实验已移除。此流程为按任务采用的策略，无新增审批关卡。

- 聊天与右侧批注已建立[共源 H5 预览入口](../desktop/preview/README.md)：`desktop` 下运行 `npm run preview`，访问本机 4176。直接构建正式 renderer、批注 HTML/preload，示例宿主与 iframe 适配独立归属 `desktop/preview/`，不改生产入口。支持页面点选、编辑/卡外取消/删除、附件与模拟发送、已发送场景、明暗/紧凑宽度和重置；11 项浏览器验收、生产及预览 typecheck、生产及预览 build 通过，无外部请求或控制台错误。截图为示例网页静态快照，原生 Guest/可信边界、真实截图采集及供应商不在本入口证明范围；旧专项 H5 保留为设计历史，后续界面迭代优先沿共源入口推进。

- 浏览器批注已按通过的 H5 完成正式实现与定向验证：[盘点、分片及证据](research/browser-annotations/implementation-plan.md)。原位连续批注、可信浮条、保存同步聊天草稿、普通发送与截图/条数历史、双版本和失败恢复已接通；48 项定向测试、完整 renderer、新旧原生隐藏窗口夹具、typecheck/build 与 Cargo 全目标检查通过，Windows 独立目录包已生成并核对归档资产。用户已反馈正式界面效果良好，真实供应商仍待体验；shell 全套有一项未涉及的 peer-thread 测试失败，Rust 格式检查有基线差异。独立截图按用户要求保留禁用占位，实际功能未实施；未替换本机日常安装，元素/截图准入不扩展，资源加载继续暂缓。

- TUI 设计重做暂缓：本轮实验效果未被用户接受，实验 TUI 不合入主线；[设计稿已保存](design/tui/README.md)，待用户修改后再确认实施范围，重启条件见 [Deferred](DEFERRED.md#tui-设计重做)。
- Desktop 累计与最近请求缓存命中率已合入主线；能力与定向回归见[用量能力 MS-019](capabilities/model-services.md#ms-019-模型用量与缓存命中观测)。本小项关闭，逐轮趋势、前缀原因与上下文组成仍在 Deferred。
- 用户体验反馈：按上表对应能力复现，再补最小定向验证；本文件不要求重新遍历已验证全部场景。
- 新需求与未决故障：[DEFERRED.md](DEFERRED.md)，重启条件成立后再定范围。
- 追溯原始方案、固定证据或取舍：[归档索引](archive/README.md)；历史计划不作为当前待办。
