# CBA Desktop：Windows 原生窗口菜单栏

## 当前切片：只收起应用菜单行

CBA 在 Windows 有系统标题栏及下方的 Electron 应用菜单行（Edit / Window）；会话名、查找、审阅则是应用内容。此次仅在创建 Windows 窗口时启用 Electron 的 **自动隐藏应用菜单栏**。不去掉系统标题、按钮、边框，不删除任何菜单项，也不合并成自绘标题栏。macOS、Linux、关闭时的草稿保存、preload 和执行能力不变。

Electron 依赖锁定 45.5.0。[同版本构造说明](https://github.com/electron/electron/blob/v45.5.0/docs/api/structures/base-window-options.md)和[实例属性说明](https://www.electronjs.org/docs/latest/api/browser-window#winautohidemenubar-linux-windows)说明此选项默认隐藏、独立按下再释放 Alt 可调出；在已显示的窗上才设置属性不会立即隐藏。[同版本窗口菜单实现](https://github.com/electron/electron/blob/v45.5.0/shell/browser/ui/views/root_view.cc#L38-L61)将菜单显示和快捷键注册分开；保留 Edit / Window 菜单对象，不能改成 `removeMenu` 或传 `null`。这是源码与文档证据，不等于实机验收。

**状态：候选、Windows 原生待验。** Mac 的类型、构建和宿主测试不替代 Windows 菜单、系统标题栏、缩放或贴靠。只有带 Windows 版本、屏幕缩放、包哈希的屏幕与键鼠记录才升级为已验证。

### Windows 复跑（PowerShell）

使用隔离的 Windows 图形桌面和目录包。原生构建、独立 sidecar 与通用 GUI 回归沿用[本机 Windows 复跑](desktop-acceptance.md#windows-本机目录包待验)，需同架构的 Node/Rust/MSVC。该脚本结束后，以同一轮的 `$app` 和 `$qa` 继续下面的**手工窗口验收**；不要同时运行本用户的正常 CBA 实例，以免单实例唤起它。无需登录、模型配置或采购新工具。

~~~powershell
$isolatedHome = Join-Path $qa 'chrome-home'
$isolatedApp = Join-Path $qa 'chrome-app-state'
$isolatedProject = Join-Path $qa 'chrome-project'
New-Item -ItemType Directory -Path $isolatedHome,$isolatedApp,$isolatedProject | Out-Null
$previous = @{}
$envNames = @('USERPROFILE','HOME','APPDATA','LOCALAPPDATA')
foreach ($name in $envNames) { $previous[$name] = [Environment]::GetEnvironmentVariable($name,'Process') }

Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $app.DirectoryName 'resources\app.asar')
try {
    $env:USERPROFILE = $isolatedHome
    $env:HOME = $isolatedHome
    $env:APPDATA = $isolatedApp
    $env:LOCALAPPDATA = $isolatedApp
    $arg = '--user-data-dir="' + $isolatedApp + '"'
    Start-Process -FilePath $app.FullName -ArgumentList $arg -WorkingDirectory $isolatedProject -Wait
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name,$previous[$name],'Process') }
}
~~~

| 验证场景 | 通过条件 |
| --- | --- |
| 冷启、重启和焦点归还 | 没有常驻 Edit / Window 第二行；原生标题、三个系统按钮和任务栏行为不变。打开隔离项目，输入测试草稿，原地操作。 |
| 单按 Alt | 实际键盘按下再释放 Alt，Edit / Window 出现并可用方向键操作。再按 Alt 或离开菜单后按系统行为收起并可回到原输入；原有菜单项目未删除。用同一份合成短文本验 Ctrl+A、Ctrl+C、Ctrl+V、Ctrl+Z（只用测试剪贴板，不截私人桌面）。 |
| 原生系统菜单和窗口动作 | Alt+Space、标题区右键仍出现 Windows 系统菜单（不是 Edit / Window）；标题空白处拖拽和双击、最小化、最大化、还原、关窗及应用重开都正常。Windows 11 可比最大化悬停与 Win+Z；某些 Snap 区域受现有最小宽约束，记录 OS 设置和约束，不能把原限制归因于本改动。 |
| 125% / 150% / 200% DPI 与高对比 | 在每个 Windows 缩放档复查 Alt、菜单可读性、系统按钮、输入与审阅；有双屏再跨不同 DPI。浅/暗、窗口未激活、高对比或对比主题分别检查。最小窗标称 680×510，观察真实 OS 限制，菜单弹出后不得盖住无法操作的内容。 |
| 关闭流程 | 在测试草稿里输入文字，通过系统关闭后重开仍保留；用 Alt 菜单操作或 Esc 不发送消息、不丢草稿。 |

用 Windows 图形捕获记录整扇窗口（含标题栏和菜单），只用合成内容。Playwright 仅截 web 内容时不能做这一项的证据。验收结束清理上述隔离 HOME、项目和应用数据；只保留必要的脱敏证据。不修改现有日常安装、PATH、真实账户或历史。

## 下一阶段：标题整合只作为原生实验

如果调出菜单流程通过，而系统标题与会话标题仍鼓起两行，再在独立实验目录试 Electron **Window Controls Overlay**。构造只用 `titleBarStyle: "hidden"` + `titleBarOverlay: true`，保留 native 控件及默认系统色；不要 `frame:false`、透明无边框、手画最小化/最大化/关闭，也不用 IPC 假造系统命令。见[Electron 45.5.0 原生控件及安全区示例](https://www.electronjs.org/docs/latest/tutorial/custom-title-bar#add-native-window-controls)。

复用仓库里的 [Windows-only 夹具](../../../desktop/test/manual/windows-chrome-lab/main.cjs)（[静态实验页面](../../../desktop/test/manual/windows-chrome-lab/index.html)）。它不进入目录包，不读取 CBA 状态、模型、凭据或项目，也不联网。只在 Windows 安装依赖后，从 `CodebaseAgent\desktop` 顺次打开两扇原生测试窗；关闭前一扇再开后一扇。沿用上一节的 `$qa`；两个模式各用独立数据目录。

~~~powershell
$probe = (Resolve-Path -LiteralPath '.\test\manual\windows-chrome-lab\main.cjs').Path
$plainState = Join-Path $qa 'chrome-lab-plain'
$overlayState = Join-Path $qa 'chrome-lab-overlay'
New-Item -ItemType Directory -Path $plainState,$overlayState | Out-Null

& .\node_modules\.bin\electron.cmd "$probe" "--user-data-dir=$plainState" "--cba-chrome-mode=plain"
& .\node_modules\.bin\electron.cmd "$probe" "--user-data-dir=$overlayState" "--cba-chrome-mode=overlay"
~~~

`plain` 保持系统标题栏，`overlay` 只叠加原生系统按钮和最小 CSS 安全区。两者使用同样的 Edit / Window 菜单。窗口正文显示标记为 `CBA_CHROME_LAB` 的日志数据副本，屏幕录制时可一并留证；PowerShell 可捕获标准输出时，同一标记下还有 resize、geometrychange 和高对比状态的日志。用合成文本测试 Edit 快捷键。只有 overlay 可见时才显示计数按钮，点击应增加计数，旁边空白才可拖动。

- 只给无交互的空白条标 `app-region: drag`；现有导航、搜索、审阅按钮或输入标 `app-region: no-drag` 或不放进拖拽区。不要截获系统 context menu 或为整个应用声明可拖。见[Electron 拖区与命中](https://www.electronjs.org/docs/latest/tutorial/custom-window-interactions#custom-draggable-regions)。
- 用 CSS `env(titlebar-area-x)`、`env(titlebar-area-y)`、`env(titlebar-area-width)`、`env(titlebar-area-height)` 放置标题安全区及给正文留顶。不要猜固定的右侧按钮宽度，也不拿浏览器宽度当物理像素。使用 `navigator.windowControlsOverlay` 的 `visible`、`getTitlebarAreaRect()` 和 `geometrychange` **记录**矩形及模式变化；未支持、不可用或全屏变化时避免把假控件绘入无有效安全区。
- 重跑上表，并设额外通过线：按钮不抢拖拽，控制区里点击/双击仍保持 Windows 系统语义；Alt 应用菜单和 Alt+Space 系统菜单均可达；最大化/还原、全屏切换、125–200% DPI 活迁、系统高对比与浅/暗都无重叠及可点击红区。Windows 11 最大化悬停和 Win+Z 的对照以[微软的 Snap 说明](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu)及同台系统实测为准。
- 找不到显示器上可重复的拖拽、系统菜单、辅助对比或标题/侧栏/审阅交叉区证据，或原生 Alt 路径有退化，就保留本阶段标准标题栏。没有本轮原生窗口运行的证据，不把 overlay 实验并入 GUI 或标记完成。
