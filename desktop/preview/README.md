# H5 预览基线与需求实验

在 `desktop` 运行 `npm run preview`，打开 <http://localhost:4176> 查看当前正式界面的预览基线。需求探索通常先复制独立实验稿，在副本里修改 UI，体验确认后再正式实现；需求结束后退出实验，基线按正式结果同步。此页提供操作方法，策略与适用条件见[界面原型先行策略](../../docs/guides/ui-prototyping-strategy.md)，不新增固定审批。

当前支持聊天、输入工具栏、批注附件与模拟发送历史，以及右侧连续批注、原位编辑、编号、浮条和禁用截图入口。顶栏可重置、载入两条示例批注、切换已发送场景、明暗和紧凑宽度。数据仅在内存中，刷新复位；不读取本机凭据或用户会话，不调用真实模型或命令。依赖准备方式见 [Desktop 说明](../README.md)。

## 创建和使用需求实验

例如要探索输入框调整，在 `desktop` 运行：

```sh
npm run preview:experiment -- create composer-layout
npm run preview -- --experiment composer-layout
```

打开 <http://localhost:4177>，顶栏会标明“需求实验：composer-layout”。可编辑源在 `preview/experiments/composer-layout/`：`src/renderer/` 是聊天及样式副本，`src/browser-annotation-preload.ts` 和 `src/renderer/browser-annotation-editor.html` 是批注副本，`preview/host.ts` 提供模拟状态。修改这些副本即可演示尚未实现的需求，正式 `desktop/src/` 和基线不受影响。esbuild 自动重建后，点击“刷新源码”查看。

创建命令复制当时工作区的界面源码及 fixture，不依赖后续正式源码更新；包括尚未提交的本地修改，创建前可先核对基线是否符合当前体验。`experiment.json` 记录来源提交和创建时间，不代表源树当时干净。副本会包含 `src/` 的类型与宿主引用依赖，浏览器只构建原预览使用的入口，不运行复制的原生宿主。依赖仍使用当前 `desktop/node_modules`，不是完整依赖归档。

同一需求继续编辑这份实验即可。名称使用 1–64 位小写英文字母、数字和连字符，已有目录不会被覆盖。目录默认被 Git 忽略，适合一次性本地探索；需要跨机器交接时，单独交付指定实验源或必要设计证据，不把本地路径当成已交付。基线与实验可以同时运行；多个实验可用 `--port 4178` 指定不同端口。

## 正式落地与退出实验

确认效果后，按正式工程的组件、数据与权限边界实施，可选择复用实验中有用的布局、样式和组件。实验目录不整体覆盖正式源码，也不直接提升为基线。

正式界面完成后，通常在基线入口重建、体验相关状态，核对正式效果与实验的差异，必要时更新 `preview/host.ts`、示例截图和交互检查。当前基线直接构建正式源码，因此“同步”主要是按实际结果核对和调整示例适配，不再复制一份长期维护的产品 UI。

需求已完成、放弃或实验不再有用时，可以先把有价值的设计结论归入对应需求资料，停止实验服务，再删除实验稿：

```sh
npm run preview:experiment -- discard composer-layout
```

命令只删除具备匹配标识的指定实验目录，不改变正式源码或基线；不会自动清理其他实验或历史专项稿。若还需对照实施，实验可暂留到不再需要时再退出。

## 可编辑源与共源关系

| 区域                                           | 唯一源码                                                                                   |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------ |
| 真实聊天、侧栏、输入框、工作区、历史消息和样式 | `src/renderer/index.tsx` 及其正式组件/CSS，预览直接构建同一入口                            |
| 原位批注卡、编号、浮条样式                     | `src/renderer/browser-annotation-editor.html` 原文，预览服务仅注入启动脚本与预览 CSP       |
| 批注 UI 事件与状态渲染                         | `src/browser-annotation-preload.ts`，仅预览构建把 Electron import 指向 `surface-bridge.ts` |
| 示例宿主数据、事件及浏览器区域的模拟适配       | `preview/host.ts`，在真实 App 启动前安装隔离 fixture API                                   |
| 示例网页                                       | `preview/page.html`，安全本地按钮和滚动内容                                                |
| 示例截图                                       | `preview/fixtures/page.png`，由本地示例网页生成的静态图片，供附件与历史消息验证            |
| 预览控制条与服务                               | `preview/index.html`、`scripts/preview.mjs`                                                |

上表是基线的源码归属；实验运行时全部对应到指定实验目录内的副本，构建不回退读取正式源码。`build/` 是可再生输出，不手工编辑、不提交。原批注专项 H5 已退役；设计历史见[批注实施记录](../../docs/archive/plans/browser-annotations.md)。

基线入口默认端口 4176，实验默认 4177；`--port` 可调整，服务始终只绑定本机回环地址。实验间短暂复制是为了快速探索，需求结束后退出，不承担两套界面的长期同步。

## 验证

在 `desktop` 运行 `npm run preview:build`、`npm run preview:typecheck`；服务运行时另开终端运行 `npm run preview:check`。检查使用独立 Edge 浏览器上下文，验证真实组件的批注编辑、附件与模拟发送，并将截图写入忽略的 `preview/evidence/`。示例截图是 `/page/` 的固定快照，不会随页面操作实时采集；修改示例网页后应重新截图更新 `fixtures/page.png`。

实验可用 `npm run preview:build -- --experiment composer-layout` 构建；类型检查用 `npx tsc --noEmit -p preview/experiments/composer-layout/tsconfig.json`。现有交互检查也可通过环境变量 `CLEW_PREVIEW_URL=http://localhost:4177` 指向实验服务；若需求改变了原交互，按新目标调整验证，不为跑旧断言退回设计。

## 平台模拟边界

浏览器不能提供 Electron 的原生 Guest、可信 sibling、IPC 来源隔离与权限执行。本入口以同源 iframe 模拟这些区域；UI 源码共用，宿主动作由显式 fixture 承担。预览 CSP 仅在本机预览响应中调整；独立示例网页允许 `unsafe-eval`，以模拟宿主执行正式 DOM 批注程序。生产 HTML/CSP、preload 和打包入口不修改。预览不能证明真实截图资格、原生焦点、权限、文件读取或模型接纳；正式行为仍需对应原生/发送夹具验证。

预览服务只提供固定路径和构建输出，不暴露任意本机路径、目录或网络代理。此入口用于快速设计和 Agent 检查，不应加入生产构建或替代正式状态所有者。指导策略见[界面原型先行策略](../../docs/guides/ui-prototyping-strategy.md)，当前任务状态见 [STATUS](../../docs/STATUS.md)。

## UI 标准件验收页

`npm run preview` 后直接打开 <http://localhost:4176/app/#ui-kit>，展示 `src/renderer/ui/` 的 19 组标准件。页面只使用自身示例状态，不读取配置、凭据或会话；返回按钮重新打开普通工作台。正式 `npm run build` 固定关闭该入口，并从 JS 产物中移除整个验收页模块。

`npm run test:ui-kit` 运行浅/深色、键盘、浮层与嵌套选择器验证。测试对验收页使用原始生产 HTML 的 CSP，并去掉无关的预览宿主 fixture 脚本，避免把 fixture 图片预取误报成 Radix 问题。与现有检查一样，可用 `CLEW_QA_BROWSER_EXECUTABLE` 选择本机 Chromium 浏览器，`CLEW_PREVIEW_URL` 指向独立回环服务。

新样式通过 `scripts/renderer-styles.mjs` 同时进入正式/预览 esbuild。Tailwind v4 使用 theme/utilities 拆分导入，基础层仅提供必要的字体、盒模型与原生默认值（包括零初始边宽），不启用全量 Preflight；迁移期工具类 important 已移除。第三方 xterm 原 CSS 在 components layer，工具类可直接表达语义主题。原语拥有自己的样式，配色、尺寸和层级由 styles/tokens.css 维护。业务样式只使用标准件和工具类，护栏无历史豁免（精确数据圆环例外除外）。
