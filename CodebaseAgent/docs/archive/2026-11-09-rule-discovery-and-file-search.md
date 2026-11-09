# 2026-11-09 项目规则发现与文件候选增强

本记录承接用户已选择的两项增强及本轮验证事实；当前动作归[STATUS](../STATUS.md)，现行语义分别归[项目规则契约](../contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)和[文件路径引用契约](../contracts/FILE_REFERENCES_CONTRACT.md)。

## 已接受范围

用户明确选择按两份固定Codex调查的建议推进：

- [根标记与fallback方案](../research/2026-11-09-project-rule-discovery.md)：用户级配置、最近根、显式列表替换、空列表禁用向上发现，以及标准规则之后的有序fallback；保留CBA权限、严格文本、预算、全局来源和Session快照。
- [文件候选方案C](../research/2026-11-09-at-file-ignore-policy.md)：默认过滤不变，同一候选框显式包含忽略文件，仅本次搜索生效；切换取消旧扫描和候选，活动Turn不新扫描，继续既有资源与权限边界。

不实施项目trust、全局规则fallback、规则热刷新、明确路径直达、改变非Git目录默认策略或任何审批策略调整。全局权限设置入口的先前交付仍见[独立记录](2026-11-09-deferred-review.md)。

## 实施前场景核对

正常场景：配置自定义标记和fallback后，新Session按最近发现根到工作区加载选中文件；被忽略日志默认不进入候选，显式切换后可以选择，提交仍只有路径文字。

失败场景：非法发现名称在配置边界拒绝；读取规则失败沿现有装配失败语义处理。候选切换期间旧结果不可确认；新扫描失败或达到资源上限明确反馈，不能伪装成完整无匹配。

边界场景：空marker只检查工作区根，空override仍遮蔽同目录后续候选，发现祖先规则不扩大工具权限。包含忽略项不跟随链接或包含`.git`行政数据，不绕过Exclusive；关闭重开恢复默认，迟到结果不能覆盖新模式。

上述场景与已接受方案一致，未发现需要重开取舍的阻塞问题，按范围实施。实际实现、验证与安装结果如下，不以已接受方案本身宣称技术完成。

## 技术实现与验证

两项代码均已完成。规则配置通过经过反序列化校验的`InstructionDiscovery`传入ToolRegistry；SessionFactory捕获策略，子方继承父Session的已应用值，根Session重开重新读取当前配置。规则快照携带候选名称，空规则Session也能提供深目录查阅指引；权限重装沿用同一策略。

文件候选框通过F9切换包含忽略项，三语首行显示模式，关闭或离开片段后复位。FileSearchUi使旧索引与匹配失效，取消旧扫描并拒绝迟到结果；新扫描仍遵守空闲及执行域门禁。包含模式不读取ignore文件，也不扩大权限、链接、`.git`及容量边界。

验证先取得两项预期失败：旧应用配置拒绝新增发现字段；旧F9按键未使候选失效。实现后相关测试如下：

| 命令 | 通过数量 |
| --- | --- |
| `cargo test --bin codebase-agent instruction_` | 8 |
| `cargo test --lib instruction_` | 5 |
| `cargo test --test project_instructions --test instruction_discovery` | 10 + 11 |
| `cargo test --offline --lib file_search::tests` | 7 |
| `cargo test --offline --bin codebase-agent tui::file_` | 16 |
| 集成后`cargo test --offline --bin codebase-agent global_permission -- --nocapture` | 3 |

本轮共60项相关测试通过。覆盖默认兼容、根替换/最近根/空列表、fallback顺序及空文件、配置保存保留、父子及重开、权限重装和空Session候选指引，以及文件包含模式/复位、旧结果、活动Turn、权限、`.git`、资源限制和三语/短窗口。统一`cargo fmt`后`cargo fmt --check`及`git diff --check`通过。

未运行全套Cargo测试、参考仓库测试或真实模型；真实终端体验及模型是否遵守新备用规则仍待用户体验。当前Auto审批仅作源码讲解，没有改变审批政策、调用真实reviewer或宣称跨模型判断质量验收。

## Windows构建安装

`scripts/dev-install.ps1`成功完成debug应用及helper的分别构建并更新本机安装。构建产物`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`与`C:\Users\Admin\.cargo\bin\codebase-agent.exe`的SHA-256均为`F5150FC2CB886F4E235C8E508EB5374B6BDA9029DA3050EF5721D53652E2083D`。路径仅用于本机交付追溯。未提交或推送Git；用户实际配置没有被本轮测试改写。
