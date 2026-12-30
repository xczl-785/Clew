# Clew Desktop UI 地基重做 · Wave 6 总交付

默认配置下，生产 renderer 的会话、三栏工作区、设置、扩展/插件、MCP、键盘交互和窄屏路径已通过实测；Mac 隔离原生 Electron/Rust 核心工作面与相关业务链路亦通过。交付当时尚未合入 master 或替换日常应用。迁移已合入 master，包含在 `v0.1.5` 中。LC 于 2026-12-30 确认迁移完成。

## 六波清零

| 阶段 | 已交付 SHA | 旧 CSS / 旧护栏发生项 |
| --- | --- | --- |
| [Step 1](2026-12-29-desktop-ui-foundation-step1.md) | 3379d6fd7433cdc47123632f6af579c8b2357613 | 29 /266 |
| [Wave 1](2026-12-29-desktop-ui-foundation-wave1.md) | f907ad771eec00b6d88f548ea519e2724dd4186c | 26 /258 |
| [Wave 2](2026-12-29-desktop-ui-foundation-wave2.md) | b84a943a7a8149ff71664c9dd9e108e7fb4e953d | 19 /243 |
| [Wave 3](2026-12-29-desktop-ui-foundation-wave3.md) | 3f71ab7bca0060b82ad59970723bb362f27a2d88 | 14 /216 |
| [Wave 4](2026-12-29-desktop-ui-foundation-wave4.md) | ab5192f1be1a6963e2a4d3d28fac474a252adc1a | 10 /203 |
| [Wave 5](2026-12-29-desktop-ui-foundation-wave5.md) | fb7ba747dbe453e22d021f64b4550c467f6aab6e | 4 /119 |
| Wave 6 | 本提交 | 0 /0 |

末波整文件删除 extension-settings.css、mcp-settings.css、style.css、desk-visual-tokens.css。基线 cc5adae7 的全部29 CSS 实际 Git 删除。src/renderer 仅 styles/index.css、styles/tokens.css；xterm 原 CSS 单入口加载到 components layer。精确数据圆环例外1，零新增旧债；禁止新增其他业务 CSS。迁移期 Tailwind important 移除，仅保留减少动态效果的两个原生可访问性 important 声明。未改变三份独立原生辅助HTML或生产 CSP。

统一标准件、Lucide、语义 Token，原本地化、测试钩子、工作区/会话/权限等业务契约保留。经用户09:10明确批准，持久 RightWorkspace 使用唯一 ui/Dialog.tsx 的 PersistentDialogSurface top-layer 适配，常规弹窗 Radix，无额外业务状态机或基线豁免。与 cc5adae7 比较，Rust、Desktop main/preload/shared 生产源码零差异。

## 可复现问题与实际修复

- 独立审查发现无 Preflight 时单边 border-solid 激活其它三边默认3px。基础层零初始边宽，消除根因。Browser toolbar 四边[0,0,1,0]，设置相邻行[1,0,0,0]；设置组 padding 四边0，实测反例加入测试。
- xterm 第三方 unlayered CSS 在移除迁移 important 后遮住语义 viewport 背景；只改变原样CSS的层归属，终端宿主/viewport色值、尺寸和真实PTY复验一致。
- 原菜单延迟回焦不应覆盖用户已经选择的新输入位置。会话目录实际异步归档/换工作区流程捕获到此竞争并精准修复；原有 Escape/Tab 回焦及独立 Chrome 10/10 即时输入均通过。插件菜单快速箭头焦点不再被首项补焦覆盖，外点击切路线同样保住焦点。
- MCP 认证 Radix Select 第一次 Escape 仅关闭选择器并保留草稿/回焦，第二次才退出编辑器；直接验证旧与新控件差别，不增主业务审批。
- 准确 680px / 750px 断点保留原含等号语义，宽窄及真实默认路径实测通过。
- 旧测试绑定迁移前已被主线替换的文案/业务契约、原生 select/details、过早读取异步状态及已删除CSS的旧fixture（包括 Windows DOM splitter）。按现役契约更新真实选择器/等待条件而不删除权限、身份、请求、几何或状态断言。原始失败及修正后日志保留。

## 最终运行证据

Apple Silicon Mac，真实 Chrome/Electron、对应当前 Rust 二进制、完全隔离 HOME/userData/临时 Git、合成/loopback 账号与内容，不接用户日常账户。

- 最终共同门禁：npm run typecheck、preview:typecheck、build、preview:build、check:ui-boundaries、test:shell **213/213**；renderer 单元 **62/62**；preview:check **11/11**；Windows 模拟 chrome DOM 多档布局/模态/安全区、真实App分栏缩放通过。Windows 模拟不是原生 Windows 认证。
- test/renderer/ 的 **19个 check 脚本、20次实际执行**（command sidecar resume 和 notify 各一遍），最终全过；另精确750px默认宽度状态补验通过。
- 基础 surface 实际无旧CSS：navigation7、message/attachment/文件与Diff/Browser/LocalPage/xterm/控制条、UI kit13组（浅/深色、窄屏、键盘、生产CSP）、批注安全呈现全过。
- 原生扩展及内置插件 Extension Settings、M2、M3三套通过；外部插件/Marketplace/UX/Copy Skills/固定布局五套通过；Chrome外部表面8组；MCP native7组（真实HTTP、STDIO取消零启动与确认后回收、CAS、OAuth仍未登录及两级Esc、资源-only授权/能力/撤销、真实Ask允许/拒绝仅一线调用与持久记录）。不联系真实外部服务。
- 最终相同生产 renderer 的真实 Mac Electron/Rust 右工作区7组、窄屏同 Guest/PTY6组、Browser Guest6组、Terminal/PTY5组、文件5组、Experience5组全部通过；真实图像15组与已发送图片编辑保留/移除/新增/纯图/缺图通过，图像协议测试使用明确标记、仅回环QA sidecar，非正式制品。Wave5 归档7组、模型3套实际原生及5套Chrome、凭据13单测、三语规则/设置/模型回归也已逐波过。
- 独立新上下文审查两遍：真实共享 H5 390/640/900/1440及设置6页、UI kit13组/生产CSP、焦点和几何；发现单边框真实缺陷后修复。最终实际生产静态dist（原 HTML/JS/CSS/CSP，隔离合成宿主bridge）6项复验通过、0 pageerror/0 CSP violation。无新增实质阻断；未把H5合成host等同真实 Guest/PTY/密钥。

最终生产 renderer SHA-256（最终共同build后回读，与独立审查产物一致）：
- index.html: 795348bcbf7b5f8cf712ed1fdf8b5ace38217ceb6647a59624193e4162044f88
- index.js: 72d19118d747e7a57f64dd60bd810050d6b3fd2f5952cc7ac4c8f1e7040c4e5e
- index.css: cdeee4b119bc0b79a5f4bcc2c7ba2ded829136dc81ce579a5d61eaff7ae7f657

工程证据：本机工程收尾记录 2026-12-29-Clew-UI-Foundation/Wave6（原始/复验日志、真实截图、native receipts、独审报告与 SHA256SUMS）。

## 未验与边界

Windows 原生窗口/输入法、真实第三方OAuth/账号/真实生产Keychain、真人实际输入和视觉主观接受度、正式签名或在线发行安装均未验。未改用户原工作区 Program/AgentLab 或日常数据、未合主、不安装日常应用。完整两遍独立技术审查不代表 LC 最终验收。
