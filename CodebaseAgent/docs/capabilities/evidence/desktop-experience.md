# CBA Desktop：当前对话的三个补齐

基于精修版 `0085450` 单独补齐。没有合并探索分支，没有改 Windows 窗口框架、会话改名、CLI、Agent 执行或审批规则。对精修界面的独立 UX 审核仍用 `0085450` 的原包，不混入这个候选。

| 位置 | 用户可以做什么 | 明确边界 |
| --- | --- | --- |
| 当前对话顶部的放大镜，或 `⌘F` / `Ctrl+F` | 在当前已展示的用户/助手消息和工具标题中查找；看匹配的消息条数，可用上一条、下一条跳转，输入框保留焦点。旧页未取时显式继续载入；手动回到最新后恢复跟随。 | 不读其他会话、原始工具参数/输出、隐藏的链接地址、审批、未展开的长文尾或磁盘未载入历史。不替代原 `⌘K` 会话名查找。不算同一消息出现了几次。详见[交互](desktop-interaction.md#当前对话查找)。 |
| 当前对话的「用量」，或在输入框输入 `/usage` | 查看主线程已持久保存的请求数、token、缓存与最近样本，按需刷新；旧记录、缓存未报告与半写尾各有提示。 | 精确 `/usage` 是本地动作，不发模型、不排队。未保存会话不读盘。不是账户、配额或账单，不合计其他会话或子代理。详见[数据来源与验证](desktop-usage.md)。 |
| 审批卡的「操作详情」 | 看清当前申请的宿主权限范围、逐条读写路径，以及是否请求联网或不受限执行。 | 范围是申请事实，不是批准结果，也不等于补丁全部目标。原显式技术详情、批准/拒绝/终止均保留；不新增原始参数或路径权限。详见[审批范围](desktop-approval-scope.md)。 |

## 可参考的参照与没做的事

- Codex 的桌面用户公开记录有独立的 [Find in task / Ctrl+F](https://github.com/openai/codex/issues/32271)：该记录用于辨认操作入口，并不证明我们亲测 Codex 或其内部搜索索引。CBA 选择当前窗口显示范围，为了可证和不查隐蔽数据，不造全库索引。
- [Codex CLI 公开使用示例](https://developers.openai.com/blog/codex-for-documentation-dagster?site_locale=en)从 `/status` 查看本会话配置和 token。CBA 沿用已存在的 `/usage`，不是移植 Codex 同名的账户/额度行为。
- 不是上一轮界面重做的延续；不扩 CLI、历史管理、透传工具内容、独立收费能力或 Window Controls Overlay。

## 复验

从 `CodebaseAgent/desktop` 使用图形会话和既有开发依赖，创建并指向独立空的 `QA` 目录。旧精修目录包保留；新包输出另设一个目录。

~~~sh
: "${QA:?设置已创建的隔离 QA 目录}"
npm ci
npm run sidecar -- --release
npm run build
./node_modules/.bin/electron-builder --dir --publish never -c.directories.output=release/experience
app="$PWD/release/experience/mac-arm64/CBA Desktop.app/Contents/MacOS/CBA Desktop"
CBA_QA_TMPDIR="$QA" node test/e2e/desktop-experience-check.mjs --packaged "$app" --artifacts "$QA/experience"
~~~

新体验驱动使用真实 Electron、真实 Rust、同一可控本机 SSE、合成 Git 和日志；不登录、不消费模型额度，文件选择器仅让测试可选入合成目录。另跑[原精修验收](desktop-polish.md#可复跑入口)的原生动作与独立 CLI 回归，不从模拟页面推定跨端接力。

**独立 Mac arm64 目录包：新体验 5/5，原精修回归 11/11。** 原生包验证实际 SSE 样本 137 输入、17 输出、31 缓存，重启后仅回到正确会话才显示；未上报不是 0，刷新和精确 `/usage` 不发模型，普通消息内出现同样字符串仍可正常发送。使用 70 条旧记录检验已加载范围和自愿翻页、首尾和上下匹配、跨会话隔离；确有工具参数和输出保存在会话，且即使用户主动展开也不进入查找。两阶段真流验证滚动锚，离开尾部未被抢跑，回到最新才恢复跟随。原生审批验证此申请的宿主路径不和当前审阅文件或原始参数混同，真实允许/拒绝落盘结果不变。另确认真实独立 release CLI 和 GUI 双向锁互斥、释放后接力，旧焦点、重命名与草稿边界照常。

- [当前会话的命中和跳转](desktop-experience-images/find-second-result-narrow-dark.webp)、[未加载旧页时的查找范围提示](desktop-experience-images/find-limited-scope-narrow-dark.webp)、[冷启回到当前会话的测量快照](desktop-experience-images/usage-history-narrow-dark.webp)。同一冻结包的合成演示，原生像素无损转码；带本机绝对路径的 scope 展开图不入仓。
- 冻结代码 `a879948`，`app.asar` SHA-256 `9fe54cea2b781c84b81796c69db37c44de99d6ebefd1bfc1265ef912253c2b09`，内置 Rust `4888f2f4e70b799dd9515f54a116eb3bf85717d6a58247461d8d1d617762c5b8`，本机 ad-hoc 签名严格通过。无新增协议、凭据或 Agent 运行语义；仅新增只读宿主投影。
- 仍未验 Windows、系统安装、公证、真实账户/模型/账单或全部辅助技术。原包的独立视觉审核继续单独进行。
