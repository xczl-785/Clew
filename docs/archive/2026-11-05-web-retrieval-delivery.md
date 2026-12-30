# 公开网页检索：P1–P3技术交付

2026-11-05，用户已确认范围、会话内存方案及[推进计划](web-retrieval/implementation-plan.md)，授权连续实施。P0单独见[真实服务记录](2026-11-05-web-retrieval-p0.md)。本文保存交付证据，用户最终确认和范围盘点见[收口记录](closed/2026-11-05-web-retrieval.md)，当前动作只看[STATUS](../STATUS.md)。

## 实现

应用普通/父子/恢复Session通过同一装配启用web_search、web_open、web_find，惰性使用匿名Parallel新MCP。采用官方rmcp3.8.0和sse-stream0.2.6；只新增三个依赖包（含rmcp使用的base64新版），不引入外部Harness运行时或完整MCP平台。

完整取得正文只保留Session内存。Unicode字符offset支持长单行续读和字面find，引用带实例作用域，LRU按正文2MiB/16MiB/64篇预算淘汰，活动强引用页面不淘汰，预选失败不部分驱逐。正文原样保留换行；源完整性Unknown与本次窗口分开。历史只按普通Output保存已返回摘录/来源，不保存另一份完整页缓存。

网络deny在宿主MCP访问前拒绝，续读/find仅查当前缓存。响应在JSON/SSE解析前累计限制8MiB，每调用owned运行体、115秒操作及5秒有界关闭；取消迟到不安装，执行容量沿原Worker回收，不绕Exclusive。三语活动名称/参数摘要已接入。

当前稳定语义归[网页规则](../../capabilities/web-retrieval.md#行为规则)，能力与测试入口见[能力页](../../capabilities/web-retrieval.md)。

## 验证

| 检查 | 本次结果 |
| --- | --- |
| cache test-first | 初始窗口stub与同scope实例引用碰撞分别预期红，修后13项通过 |
| 客户端test-first | 实际回执shape和原始字节边界先红后绿；最终14项，含本地HTTP JSON/SSE解析前上限及取消/超时连接释放 |
| 工具适配 | network deny预期红后绿；5项通过，含迟到取消、非法URL、Unicode窗口及最终JSON32KiB |
| 完整库回归 | `cargo test --offline --lib`，364通过 |
| Agent集成 | `cargo test --offline --test web_retrieval`，3通过、1显式live ignored；跨Turn/因果/普通错误恢复/持久摘录/重建引用失效 |
| 应用装配及活动 | web_聚焦3通过、1live ignored；活动模块13通过；i18n7通过 |
| 模型运行时周边 | 串行29通过、2ignored（新增纯判据测试前的批次）；默认并行一次既有日志捕获断言缺事件，单跑及整模块串行均通过，未修无关诊断 |
| Rust真实匿名服务 | `parallel_public_search_long_page_and_missing_url`显式执行通过，搜索+Python长文尾部+404，约12秒 |
| 真实模型闭环 | 既有model-11 / gpt-6.1-sol /账号Responses接入，显式live通过，约30秒；成功search→URL open→同ref find→同ref续读覆盖报告匹配→最终Markdown来源 |
| 静态 | cargo fmt --all --check、差异检查、变更文档本地链接、Windows安装器语法通过 |

真实模型首轮未通过最终续读断言。检查发现测试只允许续读find首个匹配，排除了合法后续匹配。新增确定性“第二匹配可读、错位不可读”用例，确认旧判据预期红后修正，再显式复跑同模型/目标通过。没有为该失败修改生产工具逻辑；首轮历史随测试fixture清理，不能反推当时究竟选择了哪个位置。

两次计划内轻量复核完成：P1检查预算、LRU、Unicode和引用；P3检查权限、传输限制、清理及输出。未发现阻塞。元数据裁剪提示曾被第四条警告上限隐藏，已改为保留三条原警告加裁剪提示，之后工具聚焦与完整库回归通过。

## 安装与边界

按Windows主入口 `scripts/dev-install.ps1 -NoPathUpdate` 构建并安装debug应用和匹配helper，不改PATH。安装产物与 `target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe` 的SHA-256均为：

`165a25c82666bdb1883113a8c35808b80e91e9f6400d7651f21e31c5a1287e64`

保留rmcp许可迁移文本及sse-stream双许可证，Windows安装器已交付到bin/licenses；Unix安装器补充同样材料，未作Mac安装/实测。临时probe证据仅在被Git忽略的.scratch中，不提交cookie、凭据或大段第三方源码。

用户实际TUI体验、其他模型/服务/平台的线上效果及最终理解复核仍独立，不能由本次单个模型样本代替。匿名限额、网页提取效果、acquired_at及Unknown完整性限制保持，未新增登录、浏览器、持久缓存或Skills同步。重启后用新对话体验三个网页工具；已有权限快照和网页引用不跨Session升级/恢复。

## 用户转交的CBA反馈与目标提示修正

用户随后转交真实对话截图：搜索摘要与原文核实可分开完成，定位/续读及可追溯引用已可用；CBA正确说明find仅搜索已获取文档、unknown不能解释为原网页无内容。截图同时指出web_open每次报告缺objective/search_queries，但模型工具没有这两个字段。

已通过显式真实测试复现该建议，并在Parallel适配器补充固定的“取得完整页面、保留章节和代码等资料”目标，继续请求full_content。不新增web_open参数，不过滤服务警告，不改变unknown语义。相同公开页面复测通过：警告消失、正文尾部仍可取得；另增强离线映射检查，确认其他服务warnings继续保留。

本次相关回归为客户端14项、Agent集成3项通过；两个真实服务检查保持默认ignored，其中缺目标建议检查已显式执行通过。只复跑受影响检查，不重复全工程测试或真实模型调用。登录/动态网页仍属原不支持范围，不从截图未测试项自动扩范围；失效链接已有先前404专项证据，但不能泛化为全部异常已测。

修正后的Windows debug版已按主安装脚本替换，应用安装文件与构建产物SHA-256一致：`4a44cf29b4265785aba27b9b7fec5e22c0f6caa723b21a91a156b6a80fed5105`。这替代本记录前一安装批次的应用指纹，前述功能验证的范围不因此扩大。
