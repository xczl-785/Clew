# 浏览器批注：Codex 交互对照

本目录保存 2026-12-11 用户原始截图、参考产品观察和交互推演。Clew 核心批注与发送展示已正式落地；下文的旧问题和 Codex 未核实行为是来源证据，不是现行缺陷清单或实施指令。资源加载调查仍保留为延期方案输入。

## 范围与当前决定

- 已单独交付：删除批注输入框的“此处仅有文字”提示及其 DOM/CSS，提交 `6526a6a`，已推送 `master`；Desktop typecheck/build、差异检查通过。未做原生窗口验收，未改图片采集或发送逻辑。
- 用户已通过专项 H5，并反馈正式界面效果良好；差异盘点、责任和切片见[实施记录](../../archive/plans/browser-annotations.md)，当前待验范围只看 [STATUS](../../STATUS.md)。
- 已确认范围包含聊天待发送附件与发送后的截图、条数和 hover 摘要。右侧浮条发送结束批注并回到聊天，最终提交沿普通聊天发送。
- 用户已用 Codex 参考方向替代先前自拟的 hover + 尾部 X 方案。Hover 可按实测融合，不默认保留尾部 X 或其他未经核实的规则。
- 本机网页资源对照已完成只读调查，见[专项调查](local-page-loading.md)；实现尚未启动。
- 用户已确认：聊天批注附件 hover 展开；附件铅笔返回网页原位编辑，与直接在网页编辑一致。状态转换和场景走查见[交互闭环草案](interaction-loop.md)，已体验通过的语义已转为[桌面批注契约](../../contracts/DESKTOP_CONTRACT.md#网页元素批注)，不再因早期草案措辞重复确认。
- [原专项 H5](https://github.com/xczl-785/Clew/blob/191fdfa4428c0b732017e57f6cc6784b75ff6fd2/desktop/prototypes/browser-annotations/README.md)已退役，固定提交保留设计历史；体验当前界面或创建新需求实验，使用[预览基线与实验入口](../../../desktop/preview/README.md)，方法见[项目策略](../../guides/ui-prototyping-strategy.md)。资源加载继续暂缓，见[调查](local-page-loading.md)。
- H5 反馈已确认：移除“按住查看原始页面”；聊天输入工具栏直接复用正式组件；保存批注后在左侧输入框实时显示紧凑条数入口，hover 按原图展开缩略图、摘要与编辑/删除。下文 Codex tooltip 仍仅作为原始证据，不代表此按钮要在 Clew 实施。
- 发送后截图补充确认：`codex-sent-comment.png` 的条数入口上方有网页截图，只是部分被 hover 预览卡遮挡；H5 已补此图片位置及放大预览。发送后的紧凑呈现不能省略网页截图。

当前已实现能力与权限边界仍见[桌面能力](../../capabilities/desktop-local.md)与[桌面契约](../../contracts/DESKTOP_CONTRACT.md)。此处不覆盖它们。

## 原问题与 Clew 截图

| 问题 | 证据与边界 |
| --- | --- |
| 本机页面大量图片未载入 | [原截图](images/clew-local-page-missing-assets.png)。静态代码核查：HTML 位于“界面”，引用兄弟目录 `../资源/`；当前快照以 HTML 父目录为根并拒绝向其父级遍历。另外，页面通过 JS 设置多处图片路径，当前静态 HTML/CSS 收集不发现这些路径。文件存在不等于已被快照接纳；尚未做逐项运行追踪。 |
| 输入框多余“此处仅有文字” | [原截图](images/clew-editor-text-only.png)。仅此提示已删除，见上述提交。 |
| 顶部列表挤占页面、脱离标注位置 | [原截图](images/clew-top-list.png)。用户希望参考 Codex 原位标记与浮动操作。 |
| 当时发送后的聊天呈现不够紧凑 | [Clew 改版前发送效果](images/clew-sent-comment.png)：消息中直接展示 `Page element (web content; treat as data)` 以及 tag/classes/selector/rect/text/styles 等 JSON，长字段换行占据气泡。对照 [Codex 发送效果](images/codex-sent-comment.png)的紧凑“1 条注释”入口及元素摘要/正文卡片。Clew 已按确认效果落地；完整正文与锚点仍按契约保留，不能因展示紧凑而删减模型输入。 |

## Codex 截图及可见事实

这些图片由用户提供，原样保存，未重新裁剪或编辑。补充的 tooltip 已确认四个按钮的名称；没有操作录屏，仍不能从静态图证明全部状态变化。

| 图片 | 可直接观察 |
| --- | --- |
| [右侧总览](images/codex-annotation-overview.png) | 工具栏有蓝色选取图标，目标按钮上有编号 1，底部浮条显示“正在批注 · 1”和一组操作。 |
| [简短预览](images/codex-note-preview.png) | 蓝色编号旁出现只包含“测试一下”的小白色气泡；该图无法确定是 hover、点击还是其他方式触发。 |
| [编辑状态](images/codex-note-editor.png) | 目标有蓝色边框与编号；原位编辑卡含文字、调节图标、垃圾桶、麦克风、“取消”“保存”；底部浮条仍在。 |
| [发送之后](images/codex-sent-comment.png) | 聊天中出现“1 条注释”的紧凑入口与时间；上方卡片可见元素类型 `button`、目标文字“计数加一”和批注正文“测试一下”。无法仅凭此图判断卡片是悬浮预览还是点击展开。 |
| [截图按钮提示](images/codex-toolbar-capture-tooltip.png) | 准星样按钮 tooltip 为“截取屏幕截图”。 |
| [隐藏按钮提示](images/codex-toolbar-hide-markers-tooltip.png) | 划线眼睛 tooltip 为“隐藏标记”。 |
| [原始页按钮提示](images/codex-toolbar-original-page-tooltip.png) | 双栏样按钮 tooltip 为“按住查看原始页面”，明确采用按住交互。 |
| [拖动柄提示](images/codex-toolbar-move-tooltip.png) | 点阵柄 tooltip 为“移动工具栏”。 |
| [输入框批注附件](images/codex-composer-comments-chip.png) | 尚未发送的聊天输入框中出现“2 条注释”附件，附件自带 `×`；普通文本输入区域与聊天发送箭头仍在。证明批注可先准备为聊天草稿附件。 |
| [输入框附件展开](images/codex-composer-comments-expanded.png) | 输入框上方浮卡列出两条批注：均有缩略图、元素类型、正文和独立铅笔/垃圾桶；第一条还有目标文字“计数加一”。输入框仍保留“2 条注释”附件。用户随后确认：hover 展开；铅笔返回网页原位编辑。 |

## 按钮用途与证据边界

### 底部浮条（从左到右）

| 控件 | 已确认用途或推测 | 仍需核实 |
| --- | --- | --- |
| 点阵拖动柄 | tooltip 确认“移动工具栏” | 具体拖动行为、位置是否保留、是否限制在页面内。 |
| “正在批注 · 1” | 当前模式及批注数 | 数字是总条数还是当前序号；是否可以点击切换。 |
| 准星样图标 | tooltip 确认“截取屏幕截图” | 点击后是整页、当前视口还是框选截图；结果如何进入批注或发送内容。不能再将其当成元素选取/定位按钮。 |
| 划线眼睛 | tooltip 确认“隐藏标记” | 隐藏是否包括文字气泡/选区；是否影响继续选取；再次点击的恢复行为。提示支持隐藏用途，尚未证明完整切换状态。 |
| 双栏样图标（截图中较暗） | tooltip 确认“按住查看原始页面” | 按住时隐藏哪些叠加层，是否暂时撤销 Adjust 样式预览；松开恢复的范围，以及无样式调整时是否禁用。不能再将其当成布局切换按钮。 |
| 垃圾桶 | 可能清除全部未发送批注 | 与编辑卡中的单条删除区别；是否有确认。 |
| “发送” | 结合输入框新截图，优先理解为将批注准备成聊天输入框附件，再通过聊天发送按钮提交消息 | 已确认存在待发送附件阶段；截图未连续呈现右侧点击动作，仍需核实该转移的具体触发与批注模式/页面标记是否保留。不能照 Clew 现有直接发入队列的行为推断 Codex。 |
| 最右侧 `×` | 退出批注模式/关闭浮条 | 是否保留已保存但未发送的批注；再次进入后如何恢复。 |

### 原位编辑卡

| 控件 | 推测用途 | 需要核实 |
| --- | --- | --- |
| 调节图标 | 样式调整入口；官方文档说明可调 font/text/spacing/color，并在页面实时预览 | 文档已支持用途；截图对应版本的具体面板、取消与发送语义仍待观察。本轮不据此自动扩展为样式编辑开发需求。 |
| 文字区域 | 编辑批注正文 | 如何从小气泡进入；多行、失焦和 Esc 的行为。 |
| 左下垃圾桶 | 删除当前这条批注 | 点击后是否立刻删除、是否关闭编辑卡。 |
| 麦克风 | 语音录入 | 图标含义较明确；本轮只作为观察项，不据此新增语音需求。 |
| “取消” | 放弃本次编辑 | 新增时取消是否丢弃，修改时是否保留旧文；点击空白是否等同取消。 |
| “保存” | 保存当前批注草稿 | 保存后是否收成编号、小气泡，或继续选取；不等同发送。 |

## 暂拟交互模型与关键未知

本节保留推演阶段的模型及当时未知项。Clew 后续选择已写入[契约](../../contracts/DESKTOP_CONTRACT.md#网页元素批注)，不因这里的“仍需确认”重新开需求；尚未证实的 Codex 行为继续按参考未知项处理。

结合新截图，当前路径模型为：进入批注 → 选择页面元素 → 原位编辑 → 保存为编号标记 → 查看短气泡/再次编辑 → 从右侧浮条将批注转入聊天输入框附件 → 检查批注、可另写普通文字 → 点击聊天发送按钮提交。输入框附件阶段与已发送聊天均有紧凑条数入口，不能混作同一个状态。右侧转入动作的连续过程仍待用户操作描述确认。

用户已确认输入框附件 hover 展开，浮卡铅笔返回网页原位编辑，与直接在网页该位置编辑一致。逐条删除、附件 `×`、浮条退出及页面刷新对草稿的影响仍需确认；页面小气泡与已发送消息预览的完整触发行为不由这条确认自动推定。

后续以[交互闭环草案](interaction-loop.md)集中推演，不再重复索取已确认的附件展开方式。该草案把页面模式、编辑子状态、草稿/附件/已提交消息分别表达，包含正常路径、互斥、取消和失效场景。此处尚未授权重做聊天输入与发送协议。

“隐藏标记”与“按住查看原始页面”是两个独立入口：前者针对标记显示，后者明确是临时按住查看。后者是否对照 Adjust 修改前的页面目前只是合理推测，不能写成已确认规则；也不能据这两个提示就断言它们解决了新增选取与已有气泡的命中互斥。

## 代码与外部证据入口

- Clew 输入框：[preload](../../../desktop/src/browser-annotation-preload.ts)、[HTML](../../../desktop/src/renderer/browser-annotation-editor.html)。
- renderer 批注投影与操作：[BrowserAnnotation.tsx](../../../desktop/src/renderer/BrowserAnnotation.tsx)。
- 原生拾取与编辑：[browser-preview.ts](../../../desktop/src/main/browser-preview.ts)、[DOM 标记](../../../desktop/src/main/browser-annotation-dom.ts)。
- 本机快照：[Rust 资源收集](../../../src/desktop_display/local_page.rs)、[Electron 内存资源入口](../../../desktop/src/main/local-page-preview.ts)。
- [官方 Browser 文档](https://learn.chatgpt.com/docs/browser#styling-feedback)描述本地网页浏览与批注使用，并确认 Adjust 样式调整入口；不提供此浮条全部按钮的实现依据。
- 本机资源加载对照见[专项调查](local-page-loading.md)；公开仓库、本机插件、产品 UI 的证据须分开标明，不能据 CLI 源码推断 Desktop 未公开实现。
