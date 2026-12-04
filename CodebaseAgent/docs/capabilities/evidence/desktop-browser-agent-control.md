# 浏览器 Agent 控制｜边界与复验

## 所有权与信任区

- `desktop/src/main/index.ts`、`browser-preview.ts`：只把当前真实用户手动提交登记为浏览器任务，以同一次 Start 的输入 ID 绑定项目、实际目录、来源视图与同一会话标签。没有预先授权按钮、手动关键词或发送起总超时。背景新开 Guest 先有有界视口，仍保持隐藏；显示时走原渲染器布局，窗口最小化仅清理指针。
- `desktop/src/main/browser-control.ts`：真实输入 ID／线程／writer／轮次相匹配才能路由，忽略不匹配终态；可列候选和显式换页，引用不跨目标。关闭或重载使原目标失效，不撤其他候选。可信 Stop 拦本轮所有后续浏览器工具，不改变另一任务；实际终态收口，单次动作的到期机制保留。
- `browser-control-dom.ts`：固定隔离世界程序，根页面短引用和有界可见内容，不读字段现值、存储、Cookie、其他窗口或 iframe。指针是装饰；页面可能遮挡它；停止状态只信工作台。公开页不注入 click/input 事件，同页锚点滚到存在的目标；完整公开链接由主进程 `ordinaryPublicLink` 判定后原标签原生浏览，保留既有公／私网络限制和跨 origin 拒绝，不声称所有网站的 GET 或脚本无副作用。含查询参数和明确敏感路由的公开链接不自动访问。
- `src/desktop_display.rs` 临时追加临场工具声明，保持固定模型前缀、持久工具目录与协议回执隔离。事实由 app-server 从同一个已接纳手动 Start 投影，撤销只由桌面宿主负责；没有第二份 Rust armed。任务中的工具仍可发现，停止后返回明确 stopped，不请求再次授权。已发请求不能撤回。直接打开 URL 由[显示目标](desktop-open-in-cba.md)接入同一真实任务与停止边界；打开本身不读取页面。

## 普通开发任务使用本机预览

手动 Desktop 根任务可按需打开已经运行的本机回环预览，也可用原有命令权限启动开发服务再打开；原消息无需提浏览器、网址或端口，用户不必先打开标签。地址仍须通过预览校验，标签、点击后的读回和 Stop 都属于原任务。直接打开仍钉住初始 origin；不接 LAN、凭据 URL、查询参数或明确敏感路由，不改变公开页转向本机的限制。普通动作不授予截图资格；本机截图见[单独的原生来源与呈现要求](desktop-browser-v3.md)，不取决于用户是否点名地址。

原行为基线：同源真 Rust/Electron 中，`run_command` 已启动随机本机端口，原始输入未写地址时 `open_in_cba` 回 `browser_target_blocked`，服务零请求；下一手动轮写入同地址才出现真实 GET 与观察。去掉旧地址点名门槛后，两个新会话只提交开发目标：一条访问已运行服务，另一条在隔离夹具中经既有命令权限实际启动服务。两条均验证真实 GET、点击和重读结果；第二个会话不能操作第一个的标签。各自通过真实工作台 Stop 后，观察和再打开分别明确拒绝。既有询问权限模式另走真实编辑审批，批准编辑后无须浏览器确认即打开并读到改动。命令夹具的 Full Access 只用于其启动路径，不是浏览器的额外要求。证据使用合成模型，不代替真实模型自主选择和 Windows 原生验收。

## 首次在后台打开预览

先放到后台再打开，和打开后再放到后台，原先走不同的布局路径：已有标签会保留已测量的视口，新标签在收到右侧工作区尺寸前，旧实现按父窗口当时的客户区尺寸给网页初始化。Windows 实机的最小化诊断中，已有标签仍读到 6 段文字和 4 个控件；另一轮在最小化后新开的同一测试页成功载入、但原生与 DOM 尺寸都落在最小的 64 像素分档，连续三次返回空。分档不是实测精确宽高；该轮恢复窗口后没有读回对照。 Windows 后续已实机确认修复后的新页读到内容；用于此次取证的临时启动开关和采集已撤除，本段保留历史证据。

Mac 真 Electron 与匹配的 Rust 夹具，在窗口真正最小化后才创建 Guest、首次读取前不触碰其 DOM。自然最小化的父客户区仍为 1320×840，旧、改后版都正常。另在同样真实最小化状态，仅替换客户区报告为 0×0：旧版真实 Guest 变成 1×1，观察两次均为零；改后未呈现 Guest 独立保持 640×720，首次及重复观察都有标题和按钮。恢复窗口并显式激活原标签后，同一个 Guest 使用右栏实测 395×718；前后各自只有一个 GET，不因恢复而刷新。真正隐藏（非最小化）也以相同办法复测；截图仍拒绝未呈现的 Guest，页面本身无内容仍可返回空。Mac 的尺寸替换只验证此机制，不代替改版 Windows 实机。

另用实际对话切换复验：源会话已经打开的标签仍可在后台读与点击；源会话尚无页面、先切去另一对话，再由源任务打开，旧、改后版在 Mac 都得到隐藏的 640×720 Guest，能点并读到结果。当前对话的标签和输入焦点不变，源任务完成后，另一对话用该 Guest 的准确 ID 仍无法访问；切回来源后才呈现原 Guest。显式 Stop 超出这两个展示动作，仍按原规则撤销操作。没有据此推断 Windows 的切对话场景已实测。

## 接管条位置

修复基线 `ffbfed4` 的普通宽窗全宽页脚：在同源 Rust 和 Mac Electron 的 1120×840 CSS px 流程，原条宽 1120，占窗口底部 32 px。改后同一流程条在右侧所选浏览器内（宽 359，y=89–122）；真实原生 Guest 的 y=122，测量的 DOM 视口与原生视口对齐，无需用 CSS 层级遮盖 Guest。工作台截图由可信 renderer 捕获，不含原生 Guest 像素；原生 bounds 与独立的 Guest 指针像素截图提供另一份证据。

同一源会话切另一个同 origin 标签，界面显示原标签号和“后台”，切回恢复嵌入；显式收起后在对话顶栏停止。设置及窄窗抽屉的前台保留单个后台入口；另一会话无原状态或停止按钮。实际 Stop 回到原任务，后续工具报告 `browser_stopped`，不切会话、不结束会话任务；待审批的代码操作仍由用户另外决定。窄窗 680 CSS px 的 Windows 标题区模拟下，对话顶栏及重开的覆盖窗按钮都没有进入保留条，实际可点击；Windows 原生标题栏和显示缩放待验。截图、坐标及回执可借下述合成流程复现，未使用用户状态。

## 复验入口

Mac 的隔离测试均使用本机合成模型、临时 Git、两个不含账号的 loopback 页面和真实 Electron，不使用用户历史。构建匹配的 sidecar 后，在 `CodebaseAgent/desktop` 运行：

```sh
npm run sidecar
npm run build
node --test test/browser-control.test.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-control-check.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-background-layout-check.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-background-layout-check.mjs --collapsed-client-size
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-task-workflow-check.mjs
CBA_QA_TMPDIR=/absolute/disposable/dir node test/e2e/desktop-browser-implicit-loopback-check.mjs
```

先创建绝对临时目录。可设置 `CBA_RENDERER_OUTPUT` 保存可信工作台的接管状态以及独立原生 Guest 的指针截图。工具接入、主进程作用域与网络生效以实际 E2E 为准；测试中的只读截图和受控夹具调整不是产品侧接口。

可选一次性公开 HTTPS 回归：给上面的 Electron 命令设置 `CBA_QA_PUBLIC_HTTPS=1`，使用匿名的示例页和 IANA 公开文档，不对它们发送账号、表单或模型内容。默认验证可离线复跑本机合成模型和假页面。原生 Windows/DPI、真模型自主挑选与服务端缓存命中须分别验证，不从合成模型或宿主检查外推。

Mac ARM64 真 Electron 与 Rust：实际聊天请求无需二次确认；空候选不访问网页；本机点填滚动、125% 缩放指针像素、同轮列出并换标签、旧引用不能跨标签、换会话不抢焦点、窄窗停止、遮挡/手动刷新/关闭及回环跨端口重定向有回归。真实公开 HTTPS 一次性覆盖 example.com 读取及 IANA 同源原生链接跳转后再观察；确认普通站点按钮、表单写入、跨区链接和已识别的凭据页面不进入操作闭环。Stop 后同一真实任务的下一工具调用明确收到 stopped；下一手动任务独立绑定。


任务路由回归：Mac 实测合成模型通过真实审批修改文件，再打开已知本机开发页读到改动；另公开 IANA 两页在同一任务实际打开、观察，再写回工作区。隐藏 Guest 可观察；设置页让开 Guest，受控最小化事件不撤任务。真实重开旧会话时空候选返回 `listed: []`；桥接路由失效时真实聊天仍完成，浏览器单独返回 `browser_route_unmatched`。定向宿主测试覆盖部分事实乱序、重复/旧终态、超五分钟的模拟任务时间、目标失效以及单次截止时间；真实 STDIO 验同一输入 ID 贯穿 Start、浏览器请求和终态，非手动启动不发布浏览器工具。报告的原生 Windows 偶发拒绝未在隔离 Mac 复现，不能把本轮设计变更当作现场根因。
