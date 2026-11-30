# CBA Desktop 独立验收

此页记录桌面工作流的**独立验收证据**，与制作方自测分开。先定义判据、不先判通过。真实用户数据、真实凭据、付费 API 和发布均不属于验证；开发入口、未安装的打包产物、已安装、Windows/macOS 的证据分别记录。

## 产品参照与边界

[Codex 桌面官方介绍](https://openai.com/index/introducing-the-codex-app/)明确项目下多会话并行、worktree 隔离、对话内 diff 审阅及复用 CLI 历史/配置。[官方功能入口](https://developers.openai.com/codex/app/features/)用于核对当前公开行为。上述事实不是官方组件、闭源源码或精确色值的授权或依据。是否具体贴近可见工作台单独记录；不以三栏外观替代行为证据。

## 独立判据

| ID | 走用户入口触发 | 对照物与通过判据 |
| --- | --- | --- |
| DQ-01 | 从桌面选 Git 项目、新会话、发送问题 | 真 Rust 子进程与隔离的合成服务交互，首个真实补丁要求审批；允许前文件不变，允许一次后只有指定文件变。 |
| DQ-02 | 将工作区变动展开到 diff | 文件路径和旧/新内容与 `git diff` 一致；大 untracked 文本可见且受界限，没有把整仓变动归为 agent 本轮贡献。 |
| DQ-03 | 长输出时切会话 / 输入 / 发起另一会话 | A 在输出时 B 的独立操作可完成，草稿不窜；等待 A 某次渲染完成再测试 B 不算通过。 |
| DQ-04 | 一个会话在等待审批，同时打开大 diff | 留有可发现、可操作的待审状态；用长输出或大 diff 不应吞掉或串错审批，拒绝不落盘。 |
| DQ-05 | Desktop 持有会话时 CLI 尝试恢复；释放后再恢复 | 拒绝第二个写者；释放后 CLI 看到历史；反方向同理。启动 CLI 子命令不冒充日常 TUI 的交互试验。 |
| DQ-06 | 浅/深色、窄/宽窗口，键盘走主路径 | 选中/忙碌/待批/只读既不只靠颜色，输入与审批在小窗可触达；保留对照截图/尺寸，记录未覆盖项。 |
| DQ-07 | 打包后的应用启动，CLI 从 PATH 排除 | Desktop 自带 sidecar，能跑真实会话；目录版可执行不等于签名、安装或两平台已实测。 |

### 隔离

`desktop/test/e2e/fixture.mjs` 创建一次性 Git、HOME 和 GUI 数据目录，真实读写范围仅 fixture。OpenAI-compatible 合成服务绑定随机 loopback 端口、拒绝 Authorization。普通编辑有时不需要提升权限，为验证审批，特意把 fixture 内的一个**已存在的文件**声明为只读并请求精确补丁。由用户界面允许/拒绝，不改变权限规则或承诺。

## 复跑

从 `CodebaseAgent/` 开始。磁盘参数选择**专门的空临时目录**；不要让测试进程打开工作中的项目。macOS 需要有图形会话、Git、Python 3、Node.js、Rust，以及已安装的桌面开发依赖。Windows 的交互式 CLI 需另行验收，POSIX PTY 脚本不伪装成 Windows 证据。

```sh
# QA 必须是已经创建、可删除的独立目录，不能指向现有安装。
: "${QA:?设置独立的 QA 临时目录}"
cd desktop
npm ci
npm run package:dir
cd ..
bash scripts/dev-install.sh --release --skip-build --install-root "$QA/standalone-cli"
cd desktop
CBA_QA_TMPDIR="$QA" node test/e2e/desktop-check.mjs \
  --cli "$QA/standalone-cli/bin/codebase-agent" --artifacts "$QA/shots"
CBA_QA_TMPDIR="$QA" node test/e2e/desktop-check.mjs \
  --packaged "$PWD/release/mac-arm64/CBA Desktop.app/Contents/MacOS/CBA Desktop" \
  --cli "$QA/standalone-cli/bin/codebase-agent" --artifacts "$QA/shots"
```

测试由 Playwright 点击渲染窗口；Rust stdio、审批、Git、真实 CLI 的终端、文件以及共享历史/配置没有被模拟。替身仅包括输出可控的本机模型、窗口原生文件选择器（预选隔离目录/文件）及系统确认对话框的**取消**回执。此路径不是 OS 文件选择器的手工验收。每轮自动销毁测试 Git/HOME/UI 状态；显式请求的屏幕图由调用者保存。更低层的单项 `node test/e2e/sidecar-check.mjs /绝对路径/codebase-agent` 不算桌面入口证据。

### Windows 本机目录包（待验）

在可用的 Windows 图形桌面上复用相同夹具。不需要额外安装 Playwright 浏览器，也不需要账号或 API key；需已能运行项目的原生 Rust/MSVC 构建、Windows PowerShell、Node.js 22.18+ 和 Git。以下从 `CodebaseAgent\desktop` 开始，构建的资源及 Rust sidecar 保持在项目下；不会安装系统应用、修改日常 CLI、PATH 或账户。

~~~powershell
npm.cmd ci
if ($LASTEXITCODE -ne 0) { throw 'npm ci failed' }
npm.cmd run package:dir
if ($LASTEXITCODE -ne 0) { throw 'native package build failed' }

$apps = @(Get-ChildItem -LiteralPath .\release -Recurse -Filter 'CBA Desktop.exe' -File)
if ($apps.Count -ne 1) { throw 'Expected one freshly built desktop executable; select the correct architecture explicitly if more than one exists' }
$app = $apps[0]
$sidecar = Join-Path $app.DirectoryName 'resources\bin\codebase-agent.exe'
$helper = Join-Path $app.DirectoryName 'resources\bin\mxc\0.1.0\mxc-helper.exe'
foreach ($file in @($sidecar, $helper)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing bundled resource: $file" }
}

$qa = Join-Path ([IO.Path]::GetTempPath()) ('cba-desktop-qa-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $qa | Out-Null
$previous = $env:CBA_QA_TMPDIR
try {
    $env:CBA_QA_TMPDIR = $qa
    node test/e2e/sidecar-check.mjs $sidecar
    if ($LASTEXITCODE -ne 0) { throw 'isolated stdio preflight failed' }
    node test/e2e/desktop-check.mjs --packaged $app.FullName --artifacts (Join-Path $qa 'shots')
    if ($LASTEXITCODE -ne 0) { throw 'packaged GUI acceptance failed' }
} finally {
    $env:CBA_QA_TMPDIR = $previous
    Write-Host "QA evidence (keep until reviewed): $qa"
}
~~~

- 兼容检查对齐 Windows 的 `.exe` 与 Rust/Node 两种绝对路径表示。GUI 检查包括真实审批、工作树差异和重启后项目不重复；可保留终端 `PASS` 摘要与隔离截图，用以复核。仅成功构建不算成功启动。
- 预检能验证两个真实 stdio 进程的恢复互斥；Windows GUI 复跑的最后一行会明确显示 `verifyTerminal:false`。它不会运行 POSIX PTY 脚本，因此还需在 Windows 控制台用**同一隔离用户目录**与**独立 CLI**补做双向接力，并手测原生选择器；不写用作日常开发的历史和配置。
- 首次验收没有可访问的原生 Windows 图形机或既有 Windows CI，尚未运行这些 Windows 命令。macOS 截图和测试不计作 Windows 通过。 本次适配的类型、格式、宿主 8 项及 Mac 开发态审批／差异／重启等 7 个场景已回归；未重跑独立 CLI，下面保留冻结 Mac 目录包的原始验收记录。

## 本次迭代发现并回归的问题

1. 第一条审批的合法 ID 为 0。早期 renderer 把 0 当成不存在，工具等着用户、窗口却没有审批卡。现在从桌面实际“允许一次”和“拒绝”均在隔离文件上验证。
2. 初始会话释放后，新建对话一度复用了它留下的只读页面；测试检查两次用户指令落在不同的持久化 thread ID，不以新标题冒充新会话。
3. 释放后再点击历史必须读取 CLI 刚写入的末页。如果 CLI 尚未退出，Desktop 仍可阅读和保留草稿，但不能执行；没有运行中强制接管。

4. 冷启动的项目/历史读取曾在用户选完项目后才返回，覆盖已显示的待审会话。现先恢复状态再开放入口，独立流程在首屏一可操作就选项目发起请求。

## 独立实测结论（2026-11-30）

开发态 Electron 和 macOS arm64 目录包分别以干净配置从零启动，并走完整真实交互；不是从同一个浏览器页面截图两次。另将同版本独立 CLI 安装在 fixture 专用前缀。打包态从应用内的 Rust 二进制起进程，启动时的 PATH 没有独立 CLI。未安装到系统 Applications、未接触真实账户。下表以打包态为准：

| 范围 | 结果 | 证据、注意事项 |
| --- | --- | --- |
| DQ-01、02：项目→对话→审批→审阅 | 通过 | 首个 Ask 未确认前逐字节核对文件不变；允许后通过磁盘、Git 和窗口红绿行三方比对。审阅展示整个工作树，包含不属于本轮的 untracked 文件。 |
| DQ-03：工作树、长输出与队列 | 通过 | A 仍在实际接收长流时，从已有 worktree 创建/执行 B，B 返回后再让 A 结束；返回 A 保留草稿。排队消息在 A 执行时从未抵达 provider、A 结束后才发送。此项不是 GUI 创建 Git 工作树。 |
| DQ-04：大 diff 期间审批、拒绝 | 通过 | 9,000 行 untracked fixture；在有限预览中翻到第二页，挂载不超过 151 个行节点。此时“允许一次”仍修改 **review.txt**，并未修改右栏选中的大型文件；独立新会话选择拒绝后，另一份受保护文件不变。预览截断时界面明示，并非把 9,000 行全部送进 DOM。 |
| DQ-05：与 CLI 接力 | 通过 | GUI 持有时，单独安装的普通 CLI/TUI 在真实终端恢复失败；GUI 释放后 CLI 读旧历史并成功提交一轮。CLI 尚持有时 GUI 可看到刚写入的回复、不能获取写权，自己的未发草稿仍在；然后 CLI 主动退出。 |
| DQ-06：视觉、窄窗、键盘 | 通过（所测范围） | 1330×838 宽窗：导航、会话和差异并列，审批卡与输入区仍在主栏；840×620 深色：切换项目后当前项、已完成状态和输入区可见，无水平页面滚动。710×530 下收起侧栏，检查拒绝按钮中心未被遮挡，再真实点击拒绝。用快捷键打开设置、Esc 退出；不是全量键盘/辅助技术认证。 |
| DQ-07：独立包启动 | macOS arm64 目录包通过 | 真实 Electron 应用内启动 Rust stdio、完成上述路径；安装/卸载 UX、Developer ID / 公证、Windows、Linux、Intel Mac 尚未由此套实机验收。 |
| 共享设置、已有扩展 | 通过（选测） | 通过 UI 改默认模型，读取共享配置复核；尝试从 Ask 放宽权限、取消系统确认，共享配置仍为 Ask。技能列表发现隔离项目的技能；打开父会话的历史子代理并核对子内容、只读性和父级隔离；原生选文件、内联 @file 插入均不触发额外模型请求。未测真实付费模型质量。 |

### 观察到的视觉行为

- [宽窗：大型工作树差异与审批并存](desktop-images/approval-and-review.webp)：左栏以文字标“待批”，主栏说明具体文件与动作；右侧滚动/翻页不遮盖审批按钮。
- [宽窗：真实修改与会话完成](desktop-images/turn-and-diff.webp)：diff 在任务右侧，当前文件/行号和加减符号均可见。此处没有把工作树当作“本轮产出”的标签。
- [窄窗：深色的另一个工作树](desktop-images/narrow-dark.webp)：工作树与对话选中态保持可辨，主输入区留在当前会话。
- 灰白/炭黑以阅读区为主，待批的琥珀色用于提示而非整页装饰，增删除了红绿还有符号。这与参照产品的项目导航、中心会话和就地审阅分工一致。没有对闭源客户端取色、还原私有组件或声称像素级相同。没有使用用户私有 Codex 对话作为测试数据。

截图来自以上原生应用、合成测试内容，仅无损转码，未裁剪或合成。

**可核对的最终包**：产品代码冻结于 `ffd0ede`；Mac arm64 目录包 `app.asar` SHA-256 为 `7856ca4c125e4eb6a714b57f5e17f7091268b86dd6b3d5046a733c85c10615d0`，内置 Rust SHA-256 为 `c9c1cbf894be24a5b268fac2137ccb2f8839eab24700677dc66c093ab06418bf`。独立复核 `codesign --verify --deep --strict` 成功（仅本地 ad-hoc）。上述最终冻结包全链路 7 组通过；A 已收 74,517 字节时 B 完成，切项目/输入/发送/回复这一段本次实测为 188 ms，使用本地合成服务，只是重叠执行的佐证，不代表真实模型延迟。
