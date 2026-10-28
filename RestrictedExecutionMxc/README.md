# RestrictedExecutionMxc

独立提取 Codex Windows MXC 执行链的 Rust 工程，后续通过薄接口接入 CodebaseAgent。目标是不依赖 Codex 安装、源码目录或 workspace，保留明确策略与真实执行生命周期。

- [Agent 入口](AGENTS.md)
- [当前状态](docs/STATUS.md)
- [零阶段评估](docs/phase-zero-assessment.md)
- [范围与验收任务书](docs/codex-mxc-extraction-task.md)
- [后端职责边界](docs/restricted-execution-boundary.md)
- [前轮 SDK 适配评估](docs/mxc-compatibility-assessment.md)
- [权限接入课程背景](docs/0009-permission-sandbox-integration.md)

构建、部署和运行入口在实现并验证后补充；当前文档不构成已交付能力声明。
