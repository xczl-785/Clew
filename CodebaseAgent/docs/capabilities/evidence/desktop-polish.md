# CBA Desktop 整界面精修

## 目标和证据边界

这次改的是已有的本地桌面工作流，而不是再加功能。基线 `e7e0687` 的 CBA；先照同一套合成工作区、历史和权限状态重看，再统一控件层级、行为提示、键盘与窄窗。暂停的会话内搜索、会话用量和更完整的审批投影本轮不接；也不加真实归档、全库索引、权限语义或 Git 写操作。

- 用户给出的 Windows 截图可见 1316×863 的现有「整理会话」：一张重遮罩盖全窗，保存标题和本地收藏/隐藏混在同一个表单；背景仍是另一个「新对话」。截屏只在内部比对，未存入仓库。它是触发问题的例子，不是本轮范围的清单，也不算这次 Windows 实机验收。
- Codex 的公开参照：[官方桌面介绍](https://openai.com/index/introducing-the-codex-app/)确认按项目组织会话、并行工作、就地审阅/反馈；[白皮书第 24 页](https://cdn.openai.com/pdf/8a9f00cf-d379-4e20-b06f-dd7ba5196a11/OAI_WhitePaper_Codex-maxxing26.pdf#page=24)显示中心阅读/输入区、独立滚动的产物栏、低对比度分层的浅色界面；[官方会话管理说明](https://help.openai.com/en/articles/20001333-archiving-and-deleting-codex-chats-in-the-chatgpt-app)将行上的更多操作、归档整理和删除确认分开；[官方移动审阅图](https://developers.openai.com/images/blog/mastering-codex-remote-inline-review.jpg)只提供行号、增删及反馈放置的辅助证据，不能当桌面界面。
- 没有在个人账户的 Codex 客户端打开会话。深色值、窗口宽窄规则、CBA 现有权限细节、历史显示范围及工作树审阅的精确表现由本工程根据真实行为作设计判断，不宣称来自 Codex 内部实现或像素级一致。CBA「在桌面隐藏」不终止任务或删除/归档共享记录。

## 全量复核矩阵

| 场景 | 基线问题及本轮验收动作 |
| --- | --- |
| 无项目 → 选目录 → 第一个会话 | 没有项目时空态给一个明确起点，不保留大块不可用输入。选中工作区、建空白对话、开始输入时应保持同一条视线和可预期焦点。 |
| 项目组与会话列表 → 切换 → 行操作 | 能读清当前项目、所选会话和等待审批的位置；上下文菜单与所点项目/会话绑定。改名、收藏、隐藏各自语义明确；隐藏后仍能由现有查找路径恢复。 |
| 对话正文、工具、草稿、发送 | 标题指向实际会话，长短消息的阅读节律一致。正常、流式、待发、只读接手、失败/空态可区分；切换不丢原草稿或把输入送往另一会话。 |
| 审批与真实工作树审阅 | 在真实补丁等待时可展开详细内容、读清操作目标、允许或拒绝；审阅的范围仍是工作树，新增/删除不是只靠色彩。大 diff 与窄窗不应挤掉来之不易的审批操作。 |
| 设置 | 外观仅在桌面生效，下一会话的共享默认值单列；加载、没配置、缺凭据、版本冲突的文案诚实。设置被应用后反馈清晰。 |
| 技能、子代理、文件引用 | 空/加载/错误和真实结果均有层次。子详情返列表能回到原位置；引用只往草稿插入本地路径，不假装上传或执行。 |
| 对话框、界面尺寸与键鼠 | 短表单和复杂内容用不同阅读宽度。Esc、Tab、方向键/返回、焦点归还和项目/会话导航跨页可用；浅/深色、常规/窄窗成对比对，不以脚本绿灯等同设计验收。 |

## 可复跑入口

从 `CodebaseAgent` 用独立空目录作 `QA`。依赖、Git、Python 3 和图形会话准备与[原独立验收](desktop-acceptance.md)一致；前后使用同一合成数据路径、真实 Electron、真实 Rust 和绝不访问个人会话的本地模型。若要保留旧包，给新包不同输出目录。不要把测试目录设成真实配置或现有安装。

~~~sh
: "${QA:?设置已创建的隔离 QA 目录}"
cd desktop
npm ci
npm run sidecar -- --release
npm run build
./node_modules/.bin/electron-builder --dir --publish never -c.directories.output=release/polish
cd ..
bash scripts/dev-install.sh --release --skip-build --install-root "$QA/standalone-cli"
cd desktop
CBA_QA_TMPDIR="$QA" node test/e2e/desktop-check.mjs \
  --packaged "$PWD/release/polish/mac-arm64/CBA Desktop.app/Contents/MacOS/CBA Desktop" \
  --cli "$QA/standalone-cli/bin/codebase-agent" --visual-baseline --verify-polish \
  --artifacts "$QA/after"
~~~

已有依赖和匹配的 release sidecar 时可跳过前两条构建准备。sidecar 只暂存到本项目资源目录，不安装到用户 PATH。用仍保留的旧包重拍基线时，改用 `release/mac-arm64` 的原包、`--visual-baseline --skip-terminal`（不带 `--verify-polish`）以及另一个截图目录。各自的按键、打开原生选择器和权限确认取消使用同一隔离方式；收尾不清理调用者保留的截图。

建议顺序：空态选目录 → 新建并发送 → 大 diff 中展开审批 → 同会话菜单改标题 → 明暗切换后返回会话 → 切到另一工作树 → 技能、历史子方和文件引用 → 窄窗走键盘及审批拒绝。若连接已释放，再用独立 CLI 打开同一测试会话，而不是打开生产用户历史。

## 验收状态

**独立 Mac arm64 目录包：11 组通过。** 真实 GUI 主链选项目、发送、真实补丁等候审批、允许后精确修改、拒绝不写入；长流中切到另一工作树并完成正常请求；独立 release CLI 与 GUI 双向持有时拒绝第二个写者、释放后接力。新回归覆盖改名持久到重启、窄窗差异翻看、局部 Esc 不关整个审阅、行反馈只入草稿、菜单方向键、对话框焦点循环和归还、子详情先返回列表、搜索空态，以及同名模型配置可区分。宿主、会话投影、工作树与渲染测试合计 25 通过；类型和格式检查通过。旧 Rust 二进制哈希未变。

独立对照在 1330×838 浅色、840×620 深色、710×530 窄窗同尺寸比较 11 对原生窗口，先逐对肉眼看再揭盲。新窗干净不是测试断言：对话标题和项目关系更清晰，菜单与改名分开，空态不再留假输入，长路径退到按需展开，审批缩短并留可操作区域，审阅从文件名直达文本差异。复核发现并修复了同名模型不可区分、截断数字像总数及重复 Git 头。窄栏中长标题仍按宽度截断，可用完整名称提示；710×530 完全展开审批或边看边写差异反馈时仍需局部滚动，但决策和返回都可达。未以放大冒充改进，也不声称像素复刻。

| 同一合成状态 | 原包 | 精修包 |
| --- | --- | --- |
| 初次打开，没有项目 | [前](desktop-polish-images/01-empty-wide-light.before.webp) | [后](desktop-polish-images/01-empty-wide-light.final.webp) |
| 审批和大 diff 同屏 | [前](desktop-polish-images/03-approval-review-wide-light.before.webp) | [后](desktop-polish-images/03-approval-review-wide-light.final.webp) |
| 真实修改后的审阅 | [前](desktop-polish-images/05-completed-review-wide-light.before.webp) | [后](desktop-polish-images/05-completed-review-wide-light.final.webp) |
| 对同一会话改名 | [前](desktop-polish-images/06-manage-conversation-wide-light.before.webp) | [后](desktop-polish-images/06-manage-conversation-wide-light.final.webp) |
| 710×530 待审批 | [前](desktop-polish-images/08-approval-narrow-light.before.webp) | [后](desktop-polish-images/08-approval-narrow-light.final.webp) |
| 840×620 深色工作树／会话 | [前](desktop-polish-images/09-project-conversation-narrow-dark.before.webp) | [后](desktop-polish-images/09-project-conversation-narrow-dark.final.webp) |

截图只包含合成会话，均为原生窗口像素的无损转码。带测试机器绝对路径的扩展状态不入仓。构建代码冻结于 `6854d80`，精修包 `app.asar` SHA-256 为 `b5f6881aaa1463f98b27199c903818422bb902b20b8a2f16e1be28d62f8291f3`；本地 ad-hoc 签名通过深度严格核对。基线原包仍是 [原独立验收](desktop-acceptance.md)记录的 `ffd0ede`；其 Mac 外观与本轮入口的 `e7e0687` 一致（后者改的是 Windows 路径和打包校验）。

**仍未覆盖：** 独立 Windows 实机、真实账户或付费模型、安装器、公证和系统级文件对话框的人工流程；也没有全量屏幕阅读器认证。局部键盘状态已验证，不能据此宣称无障碍合规。[审阅的独立范围](desktop-review-polish.md)与[主工作台的交互检查](desktop-interaction.md)分别保留。
