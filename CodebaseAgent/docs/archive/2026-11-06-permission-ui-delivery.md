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
