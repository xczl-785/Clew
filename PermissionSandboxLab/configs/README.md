# 可编辑实验输入

先从 [playground.toml](playground.toml) 开始，或运行 `cargo run --offline -- --init` 创建个人 `config.local.toml`。配置字段见 [CONFIGURATION](../docs/CONFIGURATION.md)。这里没有预期结果字段或测试断言。

| 文件 | 观察内容 |
| --- | --- |
| [playground](playground.toml) | 带中文注释的复制、读取实验，适合日常修改 |
| [internal-retry](internal-retry.toml) | 资源禁令与同 Call 下的一次内部资源审批重试 |
| [turn-grants](turn-grants.toml) | 轮内资源复用与跨轮失效 |
| [session-grants](session-grants.toml) | Session 资源复用与范围限制 |
| [command-session](command-session.toml) | 完整命令审批键、申请变化和跨轮复用 |
| [partial-failure](partial-failure.toml) | 前序副作用保留、后续资源拒绝 |
| [recovery](recovery.toml) | 产物核验通过后局部继续 |
| [recovery-bad-artifact](recovery-bad-artifact.toml) | 完整性要求不匹配，停止恢复 |
| [recovery-disk-full](recovery-disk-full.toml) | 部分写入普通失败，不继续提权 |
| [persistent-save](persistent-save.toml) | 保存明确的操作规则 |
| [persistent-reload](persistent-reload.toml) | 新运行重载，追加操作独立准入 |

运行方式：`cargo run --offline -- configs/文件名.toml`。持久规则两个配置按 save、reload 顺序运行，共用 `.lab/operation.rules`；其他配置每次从输入重新建立文件与授权状态。
