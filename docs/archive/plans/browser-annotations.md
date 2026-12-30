# 浏览器批注：实施与验证记录

本文件保留 2026-12-11 浏览器批注从 [H5 交互稿](https://github.com/xczl-785/Clew/blob/191fdfa4428c0b732017e57f6cc6784b75ff6fd2/desktop/prototypes/browser-annotations/README.md)进入正式实现时的差异盘点、实施切片及验证证据。实施已合入主线，用户已反馈正式界面效果良好；这里不再承担执行计划或当前状态。现行语义见[批注规则](../../../capabilities/desktop-local.md#网页元素批注)，能力见[桌面能力](../../../capabilities/desktop-local.md)，仍待体验与验收的范围只看 [STATUS](../../STATUS.md)。

## 已通过的界面与交互

- 标注模式中连续选取、保存；编号 hover 摘要，点击回原位编辑。编辑卡保存、取消、删除；点击卡外等同取消，消费此次点击，保留已有正文并恢复进入前模式。
- 底部浮条移动、隐藏标记、清空、发送和退出；去掉查看原始页面。退出保留已保存草稿，普通浏览隐藏标记。独立截图按后续明确要求保留置灰入口并提示暂未实现，不绑定实际采集；Adjust、语音未实施。
- 保存即在来源聊天草稿出现紧凑条数附件；hover 展开截图缩略图、元素摘要、正文及编辑/删除。铅笔返回来源网页同一元素编辑，正文只有一份；附件 × 解除附加，逐条删除同步删除网页草稿。
- 浮条发送结束标注并回到聊天，不创建消息；最终由现有聊天发送按钮投递正文、批注锚点和真实截图。已有普通文字、技能引用和图片保留。
- 发送后截图在条数入口上方，可放大；hover 摘要只读，时间在下方。后续编辑不能改写已提交消息。
- 页面刷新后已附摘要/截图保留，但原位编辑失效；不按旧坐标、selector 或近似文字重新绑定新文档。

## 实施前的差异盘点

| 区域 | 实施前事实与当时目标 | 正式所有者 |
| --- | --- | --- |
| 页面输入与控制 | 现有单次拾取，保存后结束；须改为持续模式、临时编辑与退出分离 | Electron `browser-preview.ts`，继续沿现有 `browser-control` 仲裁 |
| 锚点与编号 | 仅单目标候选与选框；须保留同文档真实 Element 表及多编号 | `browser-annotation-dom.ts` 的 isolated world；无通用执行或权限扩张 |
| 输入卡与浮条 | 原可信 sibling 输入卡为窄行样式；顶部列表挤页面，无底部浮条 | 可信 WebContentsView/preload，宿主校验 IPC；网页不取得发送或桌面 API |
| 图片 | 已有选框→painted→资格/像素校验→capture→复验链，批量合成普通附件 | 保留现有 main 采集与 `annotationImage`；原型固定图片不进入生产 |
| 草稿与附加关系 | renderer hook 本地数组随组件生命周期消失；原发送直接建专用队列 | Workbench 挂载下按来源 scope/browser 分组的草稿投影；main 仍是正文与目标正本 |
| 普通投递 | Start/Steer/Queue、input ID、图片 staging 与真实回执已具备 | 复用 `execute`、`ImageDrafts`、`delivery-coordinator`，移除批注自动执行入口 |
| 历史展示 | `HistoryImages` 已在消息正文上方；批注 JSON 当前直接铺正文 | 保留既有图片所有者；只为显式批注格式增加可逆只读显示投影 |

正式现有能力只覆盖 BrowserPreview 的合格 HTTP 页面；LocalPagePreview 没有批注采集入口，本轮不扩展。input/form 等元素继续按已有敏感 DOM 策略拒绝，不能从 H5 示例反推授权。本机资源加载继续暂缓。

## 数据与生命周期决定

main 发布来源浏览器的草稿快照（active/editing/available/drafts）；renderer 不单独改写正文，只管理附加关系、提交快照和展示。刷新/关闭失去目标资格，已附快照仍可阅读、移除和提交。来源校验绑定会话、页面和编辑资格，不迁移到当前浏览的其他会话。

批注以显式版本化、严格校验的正文块携带完整 note/anchor，普通文字保留在块外，图片仍是普通 attachment。此格式本身只是用户内容，不授予宿主权限；未知版本、畸形数据完整回退原文，不正则猜测历史普通文字。复制、编辑、恢复、分叉和模型接收继续使用真实完整正文。由此避免仅为显示新增另一条持久元数据通道。

真正提交继续依赖同 input ID 的 `input_recorded`。准备图片/传输失败保留原草稿；提交时锁定批注版本，迟到结果不能清除新版本或跨来源附加。图片合成占既有普通图片额度的一份，不绕过模型支持和容量限制。

## 当时采用的实施切片

1. **显示与状态基础**：显式编码往返与失败回退；已发送只读条数卡；主进程草稿快照和操作协议。验证普通文字不误识别、完整锚点不丢失、旧消息兼容。
2. **页面交互**：可信编辑卡与浮条、多真实编号、连续标注、取消/外部点击消费、滚动跟随与隐藏。验证选取不执行网页、取消保旧文、相邻目标不被旧矩形遮挡。
3. **聊天草稿与投递**：保存实时附入、hover/铅笔/删除/解除附加；通过普通聊天发送合成截图和完整正文；切换专用自动队列路径。验证图片额度、失败恢复、真实回执与重复提交隔离。
4. **生命周期与交付**：刷新/关闭/切会话/隐藏/缩窄/resize；热消息与冷历史，Queue/Steer；原生 Electron 定向夹具和截图对照。必要 typecheck/build、定向测试和文档同步后提交推送。

第 1、2 片中互不重叠的文件可并行；完成两片后一次集中轻量复核，集成后再复核共享输入与页面控制边界。已确认范围内持续推进；只有新证据要求改变范围、行为或安全边界时再讨论。

## 交付时的验证证据

第 1–4 片已完成实施、定向验证和 Windows 目录打包。H5 视觉已通过，随后用户反馈正式界面效果良好；本记录不宣称真实供应商或全部原生平台验收已完成。

已获得的证据：48 项编码/来源版本/输入恢复/图片所有权定向测试通过；完整 renderer 夹具覆盖保存不执行、原位编辑、来源隔离、既有普通图与批注截图合发、真实回执及失败取回重试不重复合成；真实 Electron 隐藏窗口夹具覆盖可信 surface、真实 PNG、暂停恢复、文档与保存双版本、deferred cleanup、surface 异常退出保留草稿；旧截图观察夹具保留敏感无图与私密拒绝。TypeScript/build 和 `cargo check --locked -p clew --all-targets` 通过。

边界：Rust `cargo fmt --all -- --check` 报现有基线格式差异，本次未改 Rust 或扩大格式修改；shell 全套有未涉及的 peer-thread 唤醒用例失败（expected 2 / actual 0），未修该范围外模块，批注相关定向用例通过。打包与原生夹具不等于真实供应商验收。

Windows 交付执行 `npm run package:dir`，目录入口为 `desktop/release/win-unpacked/Clew Desktop.exe`，需保留整个目录。已核对 ASAR 内正式 renderer、可信 surface HTML/preload、双版本守卫及 sidecar 存在；未重启用户现有应用或替换日常安装。原生 surface 进程故障会撤下选取并保留已保存草稿，夹具另验同文档新版保存/取消与延后清理；失败取回两图输入后重试仍精确两图。

维护入口：`node --test src/renderer/annotation-draft-owner.test.mjs test/browser-annotation-delivery.test.mjs`、`node test/browser-annotation-presentation-check.mjs`、`node test/browser-annotation-composer-check.mjs`、`node test/e2e/browser-annotation-headless-check.mjs`、`node test/e2e/browser-annotation-native-check.mjs`；旧完整观察夹具通过 `CLEW_QA_TMPDIR=<repo>/.scratch node test/e2e/browser-observation-native-hidden-check.mjs` 重跑。命令均在 `desktop` 执行，画像/临时 profile 不触碰用户日常数据。

验证分层：编码/草稿/版本纯测试；真实 Chromium DOM 与卡片交互；主进程 current/revision/权限与截图夹具；原生 Electron 的透明 sibling、焦点、滚动、点击穿透、拖动及缩窄。真实模型调用不作为核心行为的唯一证据。Rust wire/Cargo 若未变不增加无关 Cargo 检查；公共类型按项目要求补全目标检查。
