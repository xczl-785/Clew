# Mission

## Why

通过实现一个足够小、行为可观察的代码库理解 Agent，亲手掌握模型—工具循环、生命周期、证据获取、失败反馈、历史和恢复等 Agent Harness 核心机制，并形成可以迁移到不同代码库和技术栈的理解。

## Success looks like

- 可以把任意本地仓库绑定为只读目标，而不是写死某个项目结构。
- 能用自己的话画出一个 Turn 内多个 Step、FunctionCall 和 FunctionCallOutput 的主循环。
- 能解释 Repository Binding、Agent Runtime、工具、模型和历史分别拥有哪类状态。
- 面对路径越界、大文件、未知工具、参数错误和证据不足时，行为由测试明确规定。
- 关键代码结论能够引用真实文件和行号；未验证内容不作为事实，证据不足时明确说明未知。
- 能在不改动核心循环的情况下替换真实模型供应商、历史实现或可选仓库适配器，并用测试专用 Model 替身离线验证核心循环。
- 后续能把自己的最小实现与 Codex 等生产级 Agent 对照，说明复杂层次解决了什么问题。

## Constraints

- 第一版是只读 Agent，不执行 Shell，不修改目标仓库。
- 关键控制面手写，基础设施库可以复用。
- 确定性 Model 测试替身和 fixture 测试先于真实模型；测试替身不进入产品库 API 或 CLI Provider 能力。
- 默认使用 Rust，但目标代码库和工具契约保持语言无关。
- 每个模型可见工具结果必须有硬上限。
- 学习者必须能够解释和验证关键控制代码，不能只接受 AI 生成结果。

## Out of scope for the first version

- TUI、Desktop、IDE 和服务端产品形态；
- 写文件、Shell、编译、测试和沙箱；
- 自动压缩、并行工具和 Subagent；
- Git、CodeGraph、LSP、AST 或向量数据库硬依赖；
- 多租户、远程执行、插件市场和生产部署；
- 复制 Codex 的完整模块结构或兼容其协议。
