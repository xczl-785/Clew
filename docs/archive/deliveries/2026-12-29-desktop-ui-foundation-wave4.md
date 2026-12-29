# Desktop UI 地基迁移 · Wave 4

默认隔离预览与真实 Mac Electron 工作区均通过。右侧工作区、浏览器、本机页面、终端、文件树、文件预览及 Diff 已完成 UI 地基迁移；活跃 Guest 与 PTY 在分栏、原生顶层、展开间保持身份。继续 Wave 5–6，不合 master、不替换日常应用。

## 清零与契约

四个旧 CSS 整文件删除：right-workspace.css、workspace-files.css、workspace-polish.css、review-polish.css，14→10；护栏 216→203 个发生项，既有数据圆环仍1。无新增基线豁免。

LC 于 09:10 批准最小 PersistentDialogSurface：ui/Dialog.tsx 统一标准件内保留原生 top-layer 能力，RightWorkspace 复用，常规弹窗仍 Radix。原生生命周期、焦点和持久子树不变；不引入新状态机。护栏精确限定原生适配器与唯一业务使用位置，反例拒绝其他业务裸 dialog、其它组件调用及额外裸 dialog。AGENTS.md 同步。

原有 Diff 行反馈 Esc 增加 preventDefault，避免消除反馈时同时关闭顶层工作区；实测正常。无 Preflight 的定向边框避免其它三边出现 UA 默认宽度。xterm 第三方 CSS 不变。

## 实测

Apple Silicon Mac，真实 Chrome/Electron、当前 Rust、隔离 HOME/userData/临时 Git；合成数据，不读日常账号。
- typecheck、preview:typecheck、build、preview:build、check:ui-boundaries 全过；shell213/213（含新护栏反例），renderer62/62，preview11/11。
- 真实 Electron：右工作面7组、文件系统/搜索/精确定位5组、真实PTY5组、浏览器Guest6组、窄屏恢复/同Guest和PTY身份6组。批准的 Dialog 适配器加入后，右工作面、窄屏、Guest、PTY 四套均重新运行通过。
- 浏览器无旧CSS：文件与Diff7组、Browser/LocalPage/xterm内容、控制条4挂载、Windows DOM caption/layout、实际App resize与display routing通过。
- 完整 browser-check（含 compact review Esc/长行、输入草稿、历史、队列、审批、分层弹窗、子记录、阅读锚点）与 English/繁中 execution-locale 通过。
- 旧测试夹具补齐当前桥接回调、设置类别与焦点提交时序；Windows 夹具对齐现有 RightWorkspace 内嵌 review，未放宽安全区域和几何断言。

视觉自检：真实工作区标题、标签、文件与 Diff 排版，390px 窄屏、分栏、展开和浏览器覆盖实拍已留存。Windows 原生、真实供应商、物理输入法/剪贴板、发布包和主人体验未验；最终统一两遍独审留待全波完成。

证据：本机工程收尾记录 2026-12-29-Clew-UI-Foundation/Wave4，日志、截图与 SHA256SUMS。
