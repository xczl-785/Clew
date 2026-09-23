# Relationship with Codex

## Decision

CodebaseAgent 与 `D:\Program\codex` 保持独立：

- 独立目录；
- 独立版本控制；
- 不加入 Codex Cargo workspace；
- 不作为 Git submodule；
- 不使用 Codex 源码 path dependency；
- 不要求目标机器安装或运行 Codex。

这种关系保护了通用性：CodebaseAgent 可以把 Codex、C++ 项目或其他仓库都当作只读研究目标。

## Codex 提供什么

Codex 在本实践中承担三种角色：

1. **学习资料**：Thread、Session、Turn、Task、Step、工具闭环、历史和执行边界的真实生产实现。
2. **对照模型**：在自己的最小实现稳定后，比较哪些复杂层次解决了生产问题。
3. **压力测试仓库**：后期通过 `--repo D:\Program\codex` 验证大型 Rust workspace 的探索效率。

Codex 不承担：

- CodebaseAgent 的运行时库；
- 第一版 fixture；
- 唯一目标仓库；
- 通用 Prompt 中的预置答案；
- 本项目的版本控制父仓库。

可以借鉴 Codex 为具体场景建立的责任边界，并做符合本工程目标的微缩实现，例如把 Turn 决策、可中止的调用等待、底层执行资源和持久事实提交分开。微缩指保留解决当前问题所需的语义与所有权，不是按比例复制 Codex 的目录、类型、协议或面向 Shell/沙箱/远程执行的层次；新增层次须由本工程的可观察场景证明需要。

## Recommended comparison rhythm

```text
先定义通用行为
  ↓
在 fixture 上实现和测试
  ↓
提出一个具体差异问题
  ↓
静态阅读 Codex 对应源码
  ↓
记录为什么生产实现更复杂
```

不要先复制 Codex 类型和函数，再反向给它们寻找用途。比较应围绕行为、失败和恢复语义。

## Information that may be referenced

- Codex 学习仓库中的课程和阶段复盘；
- 当前分支源码和测试；
- Thread/Session/Turn/Task/Step 的设计动机；
- Tool Calling、Call/Output、权限、长进程和历史投影的行为；
- CodeGraph 作为大型仓库可选索引的经验。

这些内容可以在文档中用来源路径说明，但运行代码不得依赖固定的 `D:\Program\codex` 路径。若需要本地对照路径，应通过命令参数或开发者本地配置提供。

## Source and license boundary

架构思想和行为比较可以重新表述。若未来复制 Codex 或其他项目的具体代码、测试、Prompt 或资产，必须单独核对许可证、NOTICE、来源标注和兼容性，不因“学习用途”自动忽略这些边界。
