# 仓库文本搜索缺口与复现记录

登记与重启条件见 [DEFERRED](../DEFERRED.md#本地代码检索)。2026-12-22 在 Windows 工作区 `e3d56b1f` 调查，使用现有 debug 库的 `ToolRegistry::execute` 直接调用 `search_text`。未重新构建，未经过模型、Desktop 或 TUI。下文记录工具能交付的证据，不能据此推断模型一定漏答。

## 查全引用时，后续命中不可见

任务是检查工具模块中所有使用 `TurnCancellation` 的位置。先在仓库根目录用两种独立方式核对命中行分布。

```sh
git grep -c -F TurnCancellation -- 'src/tools/*.rs'
rg -c -F TurnCancellation src/tools -t rust
```

本样本两者均为 8 个文件、56 行。Git 跟踪范围、rg 忽略规则与 Clew 读取权限通常不同，复测其他仓库时应先对齐候选文件。这里统计命中行，同一行出现多次只计一行。

| src/tools 下的文件 | 命中行 | Clew 首次返回 |
| --- | ---: | ---: |
| approval.rs | 5 | 5 |
| editing.rs | 2 | 2 |
| execution.rs | 15 | 15 |
| find_files.rs | 1 | 1 |
| mod.rs | 25 | 25 |
| run_command.rs | 1 | 1 |
| web.rs | 4 | 1 |
| web_tests.rs | 3 | 0 |

对未变化的工作区连续执行两次相同请求。

```json
{"path":"src/tools","extensions":["rs"],"query":"TurnCancellation"}
```

两次均为 `returned=50`、`truncated=true`，最后一条是 [web.rs 第 3 行](../../src/tools/web.rs#L3)。按排序核对，未展示的是该文件第 42、85、139 行的 search、open、find 参数及 [web_tests.rs](../../src/tools/web_tests.rs) 第 11、24、51 行。仅看返回内容，甚至无法知道后一个文件有命中。

[搜索实现](../../src/tools/mod.rs#L932) 先收集候选路径并排序，逐文件按行做区分大小写的字面匹配。遇到第 51 条即停止，无法从这次扫描得出总数。序列化的 32 KiB 预算也可能提前减少返回条目。现有响应只给返回量、截断标记、跳过数及命中明细，没有后续位置或完整文件分布。

本例文件同目录、同扩展名，现有两个过滤条件已用尽。[工具声明](../../src/tools/mod.rs#L1525) 要求目录，单文件路径会得到 `NotADirectory`。实测改搜 `cancellation: &TurnCancellation` 得到 10 行，能看到部分后续参数，却漏掉导入和构造等写法。仍可枚举文件再逐段读取，或在获准时使用 Shell。两者都增加了验证原查询是否查全的工作。

## 长行预览可能不含命中，且未报告裁剪

在独立临时仓库只放一个 UTF-8 无 BOM 的 `src/tools/sample.rs`，内容为连续 101 个「中」紧接 `needle`，无换行。沿用上面的目录和扩展名，查询改为 `needle`。

实测返回 1 条，跳过 0 个文件，预览仅有 100 个「中」，不含查询词，且 `truncated=false`。即使整行仅 107 个字符也能触发。路径和行号仍可用于回读。

[仓库契约](../contracts/REPOSITORY_CONTRACT.md#search_text) 写的是 300 个字符，裁剪匹配或元数据时报告截断。[预览函数](../../src/tools/mod.rs#L1742) 实际取前 300 **字节**并回退至 UTF-8 边界。搜索先判断整行包含查询词，再从行首取预览，丢弃了匹配位置。单行裁剪没有传递给外层截断标记。即使统一计量单位，超长 ASCII 行尾命中仍可能不可见。

## 成熟方案对照与适用条件

| 参考 | 可以解决什么 | 在 Clew 复核什么 |
| --- | --- | --- |
| [Claude Agent SDK 的 Grep 输入与输出](https://code.claude.com/docs/en/agent-sdk/typescript#grep) | 可选文件列表、按文件计数、具体内容，支持 head_limit 和 offset。先看分布可用 8 条记录覆盖本例的文件范围。 | 计数需要扫描完整范围。区分完整计数、局部计数和因取消或权限限制未覆盖的范围。 |
| [OpenCode Grep 源码](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/tool/plugin/grep.ts) | 支持单文件、Glob、正则或字面量、大小写和数量限制，截断后引导缩小范围。 | 已知候选文件时可定向搜索。若未知最后一个命中文件，单靠收窄提示仍不足以证明查全。 |
| [ripgrep 指南](https://github.com/BurntSushi/ripgrep/blob/master/GUIDE.md) 与 [grep-searcher](https://docs.rs/grep-searcher/) | 可对比直接使用 rg、在宿主内复用搜索组件、保留现有匹配实现三种方案。 | 在同一批获准文件上比较覆盖、取消、资源占用和维护成本。外部命令与嵌入组件的权限路径不同。 |

检索接口和底层引擎可分别决定。更换引擎本身不会解决结果被截断后如何继续的问题。当前 [仓库读取层](../../src/repository/mod.rs#L216) 负责路径与权限检查、文件大小和二进制判定。搜索跳过超过 1 MiB 的文件，不跟随目录符号链接。复用组件时需核对这些边界、隐藏文件及忽略规则，不能让不可读路径经文件列表或计数泄露。未做性能基准，也未查明当初采用自研匹配的动机。

## 建议验收场景

1. 固定同目录同扩展名夹具，分别覆盖 49、50、51 条和单文件超过 50 条。保持工作区不变，验证能识别所有命中文件并取回原查询的全部命中行，无漏项或重复。区分仅需定位首个实现和必须查全两种任务。
2. 让长路径或转义文本先耗尽输出预算。确认剩余结果可定位，且清楚区分列表未完与单行预览裁剪。覆盖 ASCII、中文、跨字节边界、行尾和查询本身超过预览预算的情况。
3. 对拒绝访问、越界链接、二进制、大文件和取消分别验证。保留有界输出与宿主权限保证，不能把未搜索范围报告为零命中。

以上为复验建议。具体接口、限制值、依赖和契约变化留待立项决定。
