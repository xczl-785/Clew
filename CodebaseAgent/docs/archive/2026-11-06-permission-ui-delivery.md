# 权限界面分项交付

来源：[分项计划](../practice/permission-ui-plan.md)、用户确认的[修订H5](../assets/permission-design/README.md)。当前状态归[STATUS](../STATUS.md)，稳定操作规则归[界面契约](../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)。

## 第一项：权限切换与人工审批

`tui/permission_approval.rs`复用现有模态外壳与主题，选择档位和审批决定仍交宿主/broker处理。`details`只属于显示状态，不产生授权；新页面仍从实际ApprovalRequest读取工具、参数、理由和身份。当前标记对应实际模式，待选光标不会伪装成已经切档。完整参数不从摘要重建。新文本加入三语言既有FTL/schema，不增加生产依赖、模型调用或配置入口。

实际区域：宽屏选择66×12、Full确认66×11、人工66×18、详情66×17；40列终端分别36×14、36×16、36×21、36×21。真实生产draw的8组TestBackend缓冲和插图见[实现样例](../assets/permission-design/implemented/index.html)。插图由字符缓冲渲染，字体观感不代替原生终端；原JSON保留Reset色而不冒充确定RGB。

验证：

- 先红后绿：旧实现78×15不满足紧凑布局；未实现详情页时d后Enter会直接提交默认Denied，新测试能检出。
- 聚焦权限UI：23通过；新增4项常规回归及1项显式导出，导出单独执行1通过。
- 应用全量：662通过、20忽略；其中新增忽略项即已显式运行的缓冲导出。第一次全量在修复期间检出长路径字符格换行断言，随后以跨行完整内容断言修正并最终全量通过。
- 库本地化8通过；三语schema与键集合一致；fmt与diff检查通过。
- 独立轻量复核发现小窗口帮助/详情入口挤掉决策光标，修正为先保留正文和选中项，并添加12×6、12×9、22×9三语真实缓冲断言。一次跟进复核通过，没有剩余阻塞。

完整参数的长尾、cwd/额外权限、详情Enter不提交、Tab后重置、子请求Esc归属、Full确认与审查不可用等通过离线测试。未调用真实模型，未改底层授权、启动门禁、Thread权限持久或临时默认规则。第一项仍保留Auto模态层，后续按计划单独交付。

Windows日常安装入口 `scripts/dev-install.ps1 -NoPathUpdate` 成功，已替换用户安装版且未修改PATH；应用和安装产物指纹一致。安装不等于用户终端体验验收，Mac未在本轮验证。

第一项提交并推送为 `d9874ca`，安装指纹为 `70CD30AA9709ADA9D61EB386451CF892B9597B8E84A694E50C1F1F59524EB42B`。以下后续切片在该版本之上继续，第一项安装指纹不是最终版本指纹。

## 第二项：自动审查退出模态层

`PermissionApprovalPanel`仅收Ask，删除旧Auto 94×28绘制分支；预算超限转人工仍通过既有Ask请求弹层。`ToolNode.reviewing`只在当前已有活动组、Queued节点、完整Thread/Session/Turn/Call匹配时投影Auto pending；它不表示执行开始，不新增Trace或持久schema。Started、终态、请求消失及组结束清除此临时显示，布局缓存沿原`group_mut`更新。EventReader将前台取消保护从“任意待审批”收窄为人工Ask；Auto下普通Esc取消当前界面的Turn，不将子方同号Call当父方调用。子方仍使用独立取消入口，没有新增根TUI的子工具实时视图。

工具结果摘要从receipt.failure区分正常拒绝、审查失败、审批超时、策略禁止；恢复旧结果也使用同一映射。审查失败/超时显示失败标志及“未执行”说明，不冒充已执行命令失败；原始结果、receipt及授权门禁均不改变。超时文案采用通用“审批超时”，同时适用于人工/自动请求。

验证：

- 两项先红后绿：旧Auto请求导致panel.is_open与permissions_modal_open为true；非模态改造后通过。
- 权限UI28通过（包含第一项布局），活动显示11通过；全应用668通过、20条件忽略；本地化8通过。fmt/diff通过。
- 回归覆盖后台审查时编辑/粘贴草稿、人工fallback、普通Esc当前轮次与子方隔离、四类身份错配、请求消失、Started/组终态，以及三语结果标签基于结构化回执且不解析正文。
- 一次针对非模态/身份/取消/回执的独立轻量复核通过，无实质问题。

## 第三项：策略禁止直接返回具体调用

核对证实Forbidden在broker锁内、Full/cache/请求队列之前早退，本来就不创建审批请求；H5旧“策略拒绝”弹层只是设计示例，未曾是产品路径。本项不重造拒绝机制，仅补齐工具摘要“未执行：策略禁止”，完整政策原因继续保留在原工具结果与回执。

既有实际Agent+ToolRegistry集成 `full_dangerous_registry_call_is_forbidden_before_worker_admission` 显式执行1通过：pending为空、worker和reviewer调用为0、PolicyDeny来源、空决定、未接纳启动，原参数不变，拒绝作为该调用的工具结果保存在History，沿既有模型后续输入链继续。执行端以Spy代替，即使策略失效也不会真的运行危险样例。未调用真实模型；原生沙盒并未改动，本轮不重复前序原生验证。

第二/三项完成后再次使用日常安装脚本成功替换最终程序，未修改PATH；最终产物与安装版SHA-256一致：`F29C65093058BC2D72CE0038A44712466A842FBEB09009E1791D4C348ECDF5AC`。本轮技术交付完成，用户终端体验与真实reviewer效果仍分别核验。
