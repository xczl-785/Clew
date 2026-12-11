# 共源 H5 预览入口

在 `desktop` 运行 `npm run preview`，打开 <http://localhost:4176>。修改源码后 esbuild 自动重建，点击顶栏“刷新源码”查看；也可以普通浏览器刷新。`npm run preview -- --port 4177` 可改端口，服务始终只绑定本机回环地址。`npm run preview -- --build` 仅构建，不启动服务。

当前可体验正式聊天界面、输入工具栏、草稿附件、模拟发送及截图历史，以及右侧连续批注、原位编辑、编号、浮条和禁用截图入口。顶栏可重置、载入两条示例批注、切换已发送场景、明暗和紧凑宽度。所有项目、对话、模型配置、发送结果均为内存示例；刷新会复位，不读取本机凭据或用户会话，不调用真实模型或命令。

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

`build/` 是可再生输出，不手工编辑、不提交；这里不复制正式 React 界面或 CSS。原专项 [批注 H5](../prototypes/browser-annotations/README.md) 仍保留设计历史，共源入口的正式界面跟随生产源码。

修改聊天或批注设计时，直接修改上表的正式 UI 源码；示例状态与宿主事件才修改 `host.ts`。服务会自动重建，点击“刷新源码”加载新结果。新增场景优先延续此入口，不再复制整套聊天结构。

## 验证

在 `desktop` 运行 `npm run preview:build`、`npm run preview:typecheck`；服务运行时另开终端运行 `npm run preview:check`。检查使用独立 Edge 浏览器上下文，验证真实组件的批注编辑、附件与模拟发送，并将截图写入忽略的 `preview/evidence/`。示例截图是 `/page/` 的固定快照，不会随页面操作实时采集；修改示例网页后应重新截图更新 `fixtures/page.png`。

## 平台模拟边界

浏览器不能提供 Electron 的原生 Guest、可信 sibling、IPC 来源隔离与权限执行。本入口以同源 iframe 模拟这些区域；UI 源码共用，宿主动作由显式 fixture 承担。预览 CSP 仅在本机预览响应中调整；独立示例网页允许 `unsafe-eval`，以模拟宿主执行正式 DOM 批注程序。生产 HTML/CSP、preload 和打包入口不修改。预览不能证明真实截图资格、原生焦点、权限、文件读取或模型接纳；正式行为仍需对应原生/发送夹具验证。

预览服务只提供固定路径和构建输出，不暴露任意本机路径、目录或网络代理。此入口用于快速设计和 Agent 检查，不应加入生产构建或替代正式状态所有者。指导策略见[界面原型先行策略](../../docs/guides/ui-prototyping-strategy.md)，当前任务状态见 [STATUS](../../docs/STATUS.md)。
