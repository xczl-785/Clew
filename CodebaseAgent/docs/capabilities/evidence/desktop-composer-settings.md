# 输入与本机设置的真源对照

基线 `823132f`。只改桌面入口、显示和本机偏好；不改 Agent 执行、权限门槛、模型鉴权或共享历史规则。已验证的 Ariadne 模型接入是独立能力，不在这里重验或改写。

## 输入栏与参考

- **权限位置：**本机已安装 Codex Desktop `26.1120.50957`（build 30866）的普通多行输入卡片，`FooterInlineControls`/`AdaptiveFooter` 左组 `leadingActions` 为添加→项目→权限；与 [Codex 权限入口说明](https://learn.chatgpt.com/docs/permission-modes#choose-a-mode)一致。以该布局移动 CBA 原入口，不另起外置行。保留原三档、原生提权确认、配置版本检查和 Escape 恢复焦点，仍只改变以后新建会话的共享默认。Codex 对话模式不是 CBA 新会话默认；其设置的只读 Default permissions 或 Full Access 菜单显示开关都没有照搬为新的授权能力。已安装包组件静态核对，不进入用户已登录窗口。
- **上下文：**移植 Ariadne `921008a0d42700321e8d81a90f834cccf82f5bf5` 的 `ConversationContextGauge` SVG、16px 尺寸、输入栏右侧位置及 hover/键盘焦点短提示。点击不打开菜单、不发请求。外观的显示开关本机保存、默认开。保持 CBA 白名单输入估算、有效容量及自动压缩阈值；精确量及来源供辅助技术读取，没有样本不画 0，压缩开始清旧值、保留实际压缩状态。`/usage` 仍是另一个独立累计读出。

## 设置能力与边界

依据 [Codex 通用与外观设置](https://learn.chatgpt.com/docs/app/settings)、[键盘命令](https://learn.chatgpt.com/docs/app/commands#keyboard-shortcuts)及上一轮已交付盘点。安装包实际 General 映射发送三档与稳态 Enter/Steer；两类字号独立。

| 入口 | 实际作用 |
| --- | --- |
| 通用 · 发送快捷键 | Enter（原默认）、只在多行用 ⌘/Ctrl+Enter、始终用 ⌘/Ctrl+Enter。Shift+Enter 换行。中文 IME 未确认、keyCode 229、长按重复不可提交，按宿主平台选修饰键。 |
| 通用 · 运行中消息 | 默认同轮插话，也可改为下一轮排队；输入栏保持明确的另一动作。只决定今后的提交，不搬动现有队列，不改审批、停止、冲突或失去写者的旧规则。 |
| 外观 | 正文、输入及设置文字字号与代码字号分开预览和复位；不缩放整窗、不是改变系统字体。上下文环可隐藏。 |
| 快捷键 | 只读速查当前平台已实现操作；不会把 Codex 的命令面板、改键等未实现能力列进来。 |
| 已归档会话 | 一个中央入口，手选已登记工作区后才请求现有分页。只读打开和恢复原会话 ID；没有后台遍历、正文扫描或删除。 |
| 权限与配置来源 | 只读区展示真实共享新会话默认、工作区绑定、平台、共享配置和本机桌面偏好位置。当前运行权限目前未由桌面投影，明确显示未报告，绝不把默认值当实际执行权限。不读取配置正文、环境值或凭据，不制造 Codex 配置层。原来的默认设置控件/确认仍独立。 |

发送、跟进、字号、圆环只是本机桌面状态；共享默认权限仍由原 CBA 配置保存。未纳入通知、防休眠、规则编辑、上下文压缩或权限协议专项。

## 复验

使用隔离 HOME/桌面数据及本地合成 provider 的**实际开发版 Electron 与原 Rust sidecar**；没有打包、动用户进程、读真实钥匙串或访问付费 API。macOS 实操不替代 Windows 实机；Windows 修饰键由确定性测试覆盖。

- 输入真窗 7 组通过：权限左置、三档、Escape、窄窗，环的鼠标/键盘与按需隐藏，真实压缩丢弃旧样本再测、`/usage` 分轨及冷启。模型设置/凭据和会话状态定向回归 34 项通过。
- 设置真窗 8 组通过：三档发送、可信 Chromium 中文组合事件不误发（非系统候选窗自动化）、实际 Rust 同轮插话/下一轮排队、权限读取不写配置、本机偏好冷启、中央归档无闲置遍历且按原 ID 恢复。Shell/边界 23 项、类型与差异检查通过。

| 对照状态 | Ariadne 实际源渲染 | CBA 实际开发版 |
| --- | --- | --- |
| 1330×838，空输入无样本 | [无圆环](desktop-composer-settings/ariadne-fresh.png) | [无假零](desktop-composer-settings/cba-fresh.png) |
| 1330×838，悬停，7361/64512 | [16px、11%](desktop-composer-settings/ariadne-sample.png) | [相同环和短提示](desktop-composer-settings/cba-sample.png) |
| 680×530，键盘聚焦，7380/64512 | [窄窗口](desktop-composer-settings/ariadne-narrow.png) | [暗色窄窗口](desktop-composer-settings/cba-narrow.png)，此组仅比较尺寸/状态，不比较色值 |
| 压缩过程，源状态不同 | [Ariadne 压缩中暂留上次估算](desktop-composer-settings/ariadne-compacting.png) | [CBA 立即隐藏旧估算](desktop-composer-settings/cba-compacting.png)，新预检才恢复 |
| 左下权限 | 已安装 Codex 的原组件父链（非用户窗口截图） | [宽窗](desktop-composer-settings/cba-permission.png) |
| 本机偏好与事实 | 已安装实现 + 上述官方文档 | [外观](desktop-composer-settings/settings-appearance.png) · [归档](desktop-composer-settings/settings-archive.png) · [权限与来源](desktop-composer-settings/settings-sources.png) |

Ariadne 图使用实际源组件、CSS 和运行状态投影，输入为隔离合成值；[源哈希与测量](desktop-composer-settings/ariadne-source.json)。两边宿主外壳不是同一应用，不以全窗像素相同作结论。

```sh
# 在 CodebaseAgent/desktop，按本地正常流程准备 resources/bin/codebase-agent
export CBA_QA_TMPDIR=/absolute/disposable/scratch
mkdir -p "$CBA_QA_TMPDIR"
npm run build # 复跑用开发产物，不制作包；在未被操作的工作副本执行
node test/e2e/desktop-context-check.mjs --dev --fixtures "$PWD/test/e2e" \
  --artifacts "$CBA_QA_TMPDIR/context-artifacts"
node test/e2e/settings-preferences-dev.mjs --cli "$PWD/resources/bin/codebase-agent" \
  --artifacts "$CBA_QA_TMPDIR/settings-artifacts"
```

实际操作入口仍是 `npm run dev`。选取的证据在同目录 `desktop-composer-settings/`； [上一轮纯模型接入复跑](model-connection-astra6-delivery.md)不代替本轮验证。
