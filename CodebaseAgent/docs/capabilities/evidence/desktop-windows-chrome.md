# CBA Desktop：Windows 原生窗口菜单栏

## 当前布局：系统窗控与会话工具分行

Windows 普通主题默认使用 Electron 的原生 Window Controls Overlay：系统窗控独立在顶部，会话标题与操作完整显示在下一行；最小化、最大化/还原和关闭仍由 Electron/Windows 提供。保留 Edit / Window 菜单及快捷键；菜单行默认隐藏、独立按下再释放 Alt 可调出。macOS、Linux、窗体关闭保存、preload 及 Agent 执行/审批不变；没有手画系统按钮或引入全屏状态持久化。

- 左上角沿用同一个侧栏开关，独立顶区其余空白可拖。会话和审阅均在此顶区下方，不受右侧系统按钮预留宽度挤压。首次尚未收到可信几何时先保留安全顶距。
- 仅顶部系统区的空白处可拖；下一行标题和工具为普通内容。侧栏开关、审阅动作、输入框和宽度调节仍可点；打开窄侧栏抽屉或模态时，拖区停用。
- 系统按钮在正常模式按当前应用主题设置前景；已运行的 Overlay 切换系统高对比时用系统背景和文字颜色。若启动时已有系统高对比、Overlay 创建报错或显式带 `--cba-native-titlebar`，则用标准 Windows 标题栏，菜单行仍由 Alt 调出。回退需完全退出重启，不修改配置或草稿。
- 参考 [Electron 45.5.0 原生按钮例程](https://github.com/electron/electron/tree/v45.5.0/docs/fiddles/features/window-customization/custom-title-bar/native-window-controls)、[隐藏菜单参数](https://github.com/electron/electron/blob/v45.5.0/docs/api/structures/base-window-options.md)、[菜单快捷键注册](https://github.com/electron/electron/blob/v45.5.0/shell/browser/ui/views/root_view.cc#L38-L61) 与 [OpenCode 的对比主题处理](https://github.com/anomalyco/opencode/blob/dev/packages/desktop/src/main/windows/defaults.ts#L49-L81)。沿用 Electron 例程的标准 frame 选项，不照抄 OpenCode 的 frame=false。

**状态：2026-12-04 Windows 真机已确认普通布局、窗控与基本体验通过；用户明确跳过并不再需要 Windows Overlay 模式下的 `Alt` 应用菜单栏项。** Mac 的类型、构建和宿主测试，以及 Chromium 的合成几何（宽/窄、右/上审阅、暗/亮、抽屉/模态与几何退让），不能证实 Windows 全部缩放或高对比组合。若有异常，退出后可立即用标准标题回退，不必重编或删除数据。

### Windows 快速试用与回退（PowerShell）

先在持有该版本源码的 `CodebaseAgent\desktop` 构建目录包，沿用项目原有 Windows 工具链，不移动、删除或重装现有 CBA。先关闭同一用户下正在运行的 CBA，以免旧实例接走新启动。要与日常数据隔离时用下一节的命令。

~~~powershell
npm.cmd ci
if ($LASTEXITCODE -ne 0) { throw 'npm ci failed' }
npm.cmd run package:dir
if ($LASTEXITCODE -ne 0) { throw 'native package build failed' }
$apps = @(Get-ChildItem -LiteralPath .\release -Recurse -Filter 'CBA Desktop.exe' -File)
if ($apps.Count -ne 1) { throw 'Select the executable from the release folder for your architecture.' }
$app = $apps[0]
Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $app.DirectoryName 'resources\app.asar')
Start-Process -FilePath $app.FullName -Wait

# 若要恢复标准标题栏，先完全退出前一窗，再启动：
Start-Process -FilePath $app.FullName -ArgumentList '--cba-native-titlebar'
~~~

最短一轮：打开/关闭右侧审阅，再缩到最小窗，确认顶部按钮不被系统三键压住；点最小化、最大化、还原、关闭，空白处拖动及双击，分别按 Alt 与 Alt+Space；完全退出后用回退命令启动。调整 Windows 缩放或对比主题后再做一次。对比主题下冷启应为标准标题栏；已运行的 Overlay 切入高对比，原生按钮应保持可见且可按。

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
| 冷启、重启和焦点归还 | 普通主题窗控独立在顶条、应用标题在下一行，原生三个按钮和任务栏正常，Edit / Window 不常驻。无审阅、右侧审阅、窄窗上方审阅各检查关闭按钮、侧栏开关与查找入口。带 `--cba-native-titlebar` 重启后标准标题栏恢复。 |
| 单按 Alt | 实际键盘按下再释放 Alt，Edit / Window 出现并可用方向键操作。再按 Alt 或离开菜单后按系统行为收起并可回到原输入；原有菜单项目未删除。用同一份合成短文本验 Ctrl+A、Ctrl+C、Ctrl+V、Ctrl+Z（只用测试剪贴板，不截私人桌面）。 |
| 原生系统菜单和窗口动作 | Alt+Space、标题区右键仍出现 Windows 系统菜单（不是 Edit / Window）；标题空白处拖拽和双击、最小化、最大化、还原、关窗及应用重开都正常；若可进入全屏也检查进出，不要求跨重启保存全屏。Windows 11 可比最大化悬停与 Win+Z；某些 Snap 区域受现有最小宽约束，记录 OS 设置和约束，不能把原限制归因于本改动。 |
| 125% / 150% / 200% DPI 与高对比 | 在每个 Windows 缩放档复查 Alt、菜单可读性、系统按钮、输入与审阅；有双屏再跨不同 DPI。浅/暗、窗口未激活、运行时切换高对比以及高对比下冷启标准标题栏分别检查。最小窗标称 680×510，观察真实 OS 限制，菜单弹出后不得盖住无法操作的内容。 |
| 关闭流程 | 在测试草稿里输入文字，通过系统关闭后重开仍保留；用 Alt 菜单操作或 Esc 不发送消息、不丢草稿。 |

用 Windows 图形捕获记录整扇窗口（含标题栏和菜单），只用合成内容。Playwright 仅截 web 内容时不能做这一项的证据。验收结束清理上述隔离 HOME、项目和应用数据；只保留必要的脱敏证据。不修改现有日常安装、PATH、真实账户或历史。

## 独立实验：不安装应用也能核对原生几何

如果某台 Windows 出现重叠，先用已存的独立夹具定位是否为 Electron 或系统几何。夹具的构造只用 `titleBarStyle: "hidden"` + `titleBarOverlay: true`，保留 native 控件及默认系统色；不要 `frame:false`、透明无边框、手画最小化/最大化/关闭，也不用 IPC 假造系统命令。见[Electron 45.5.0 原生控件及安全区示例](https://www.electronjs.org/docs/latest/tutorial/custom-title-bar#add-native-window-controls)。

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
- 找不到显示器上可重复的拖拽、系统菜单、辅助对比或标题/侧栏/审阅交叉区证据，或原生 Alt 路径有退化，就保留本阶段标准标题栏。应用候选可以试用，但没有本轮原生窗口的证据，不标为实机通过。夹具本身始终不进入安装包。

### 无 Windows 时的渲染回归

从 `desktop` 运行 `npm run build`，设 `CBA_CHROME_BIN` 指向已安装的 Chrome/Chromium，再运行 `node test/e2e/windows-chrome-layout.mjs`。夹具加载构建的 CSS 和同一份几何监听脚本，输入为合成矩形，不启动产品、用户浏览器配置或后端。它验证布局与模式隔离，不能替代原生 hit testing。

## macOS 非回归（不是 Windows 结果）

从 Windows 候选代码 `9b626bc1b2dcfd81a8a06fe4a256b48859e92013` 构建严格签名的 Mac 目录包，asar `18dec1310cccece298e0cdd5d381318b69a36248c6126544e4e02c87d9bd8e47`。真实 Electron 冷启与重启均沿原 Mac 路径，没有 overlay 查询标记；完整宿主消息和隔离项目使用真实 Rust，体验 **5/5**（审批与落盘、用量恢复、查找分页及流式阅读）。`test/e2e/desktop-experience-check.mjs --require-native-chrome-path --packaged …` 保存等效标记检查，需隔离 `CBA_QA_TMPDIR`。六组注入宿主校验覆盖 Windows 选项与回退、Mac/Linux 原参数及完整 file URL（去掉查询串的错误发送方仍拒绝）；属模拟。Windows Alt/Alt+Space、系统控件和 DPI 高对比仍待在 Windows 真窗走上面步骤。
