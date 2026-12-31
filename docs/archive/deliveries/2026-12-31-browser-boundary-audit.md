# Desktop 浏览器边界审计（2026-12-31）

基线：`f1c24e2f78c9a33466cc26b43d2e4a19255ff97a`（v0.1.5）。本项只审计[现行浏览器契约](../../../capabilities/desktop-local.md#手动网页预览)，不把个人桌面预览升级成通用网络沙箱。

## 结论与实际条件

- **默认本机开发页通过**：macOS arm64，Electron 45.5.0 / Chromium 156.0.8078.109，真实隐藏 BrowserWindow + 生产 `BrowserPreviews` / `BrowserControl`，独立临时 profile、合成 HTTP/HTTPS/WS 服务。未安装/替换日常应用，无真实账号或模型调用。
- **确认并修复一个违约窗口**：Agent 新建 Guest 初次载入结束后、第一次 observe 前，原本丢失初始 origin 钉住。页面脚本发起同源请求、服务器再 302 到另一端口时，基线目标服务器收到一次 `/escaped`；修后收到 **0 次**。同源重定向仍通过。
- **初次审计确认默认公网真缺口**：系统 DNS 将 `www.iana.org` 返回为 `198.18.0.150`（TUN Fake-IP），旧主进程逐请求解析IP分类拒绝，报 `ERR_BLOCKED_BY_CLIENT`；同环境 `curl --noproxy '*'` 可得到 HTTPS 302。
- **按 LC 明确新口径拆除旧限制后，默认公网实测通过**：同一 Mac 默认 TUN、DNS 仍返回 `198.18.0.150`，无 DNS 映射、白名单、代理环境变量或系统代理改动；IANA→RFC Editor 真实 HTTPS、公开跨 origin 导航、jsDelivr CSS 和公开 WSS 握手全部通过，留存回调证据表明应用 `resolveHost` 调用 0 次。先前真实公网 DNS 映射仅是故障定位，不再是运行条件。

## 约束实际在哪一层

| 规则 | 实际负责层 | 本次证据 |
| --- | --- | --- |
| 手动公开 HTTPS；loopback HTTP(S) | Electron 主进程 `previewAddress` / `allowedPreviewRequest` 分类；Chromium 执行连接、证书验证 | 127.0.0.1、localhost 页面/点击/SPA 正常；自签 HTTPS 被 Chromium `ERR_CERT_AUTHORITY_INVALID` 拒绝，无 HTTP 请求 |
| 公开页 URL 公私分区，子资源与 WSS 同样检查 | 主进程 Session `onBeforeRequest` 校验 URL；不额外解析 DNS；另保留 Chromium 权限拒绝/Permissions-Policy | 私网、回环、元数据 IP 字面地址和已知本地域名 HTTPS/WSS 失败，生产回调记录 `cancel:true`，非仅靠 CSP；本地目标 0 请求。公开 WSS 握手成功。 |
| 代理与 DNS 路由 | Electron public partition `setProxy({mode:"system"})`，local `mode:"direct"`；实际网络由 Chromium 系统栈负责 | 生产调用记录两区模式；系统 Fake-IP 无修改，真实公开 HTTPS/CDN/WSS 通过，app DNS 调用0；localhost/127 HMR通过。 |
| 手动页同区正常跨源、顶层跳转、重定向 | 主进程 `will-frame-navigate` / `will-redirect` + 请求回调；手动页没有全局同源锁 | 本机普通 302、不同回环端口、IANA→RFC Editor 成功；跨区跳本机未发出请求 |
| Agent 新开网页初始 origin 钉住 | 主进程 Guest 保留绑定活跃任务身份的 `agentOpenOrigin`；沿既有顶层导航/请求校验执行 | 首载完成→同源302→异源端口，修前1请求、修后0请求；首载完成后的同源302成功 |
| 合法 CDN、SPA、本地 HMR/后端 | origin 钉住仅针对顶层文档，不施加于合法子资源；Chromium 仍负责 CORS、CSP | 公开 jsDelivr CSS 实际加载；127.0.0.1 与 localhost 的 WS 握手成功；SPA pushState 成功 |
| 账号、Cookie、DOM 与工作台隔离 | 每 Guest 独立非持久 Session，sandbox/contextIsolation、无 Node/无 preload；主进程 IPC 只接受当前工作台主框架 | 同 origin 的两个 Guest 与 defaultSession Cookie/localStorage 不共享；页面 `require/process/window.clew` 均 undefined；密码值不进入 Agent observe。IPC sender/frame/url 检查为源码核对，不冒充本次原生 IPC 攻击实测 |
| HTTP 认证、弹窗、下载 | 主进程 login / setWindowOpenHandler / will-download；证书由 Chromium | HTTP认证提示拒绝，弹窗目的地0请求，下载明确拒绝；未测试真实账号登录/客户端证书 |
| 工具发布、来源与取消 | Rust `src/desktop_display.rs` 绑定真实手动任务、Turn/Call、取消和4秒请求期限；主进程复核连接/input/writer/scope并管理动作租约 | 本次42项主进程单测；Rust是源码核对，未重新运行完整 Rust→renderer→native 真实聊天链路 |
| Stop | 主进程 `BrowserControl.stop` 撤销该绑定动作/打开租约；正在初始打开时调用 `wc.stop()`；不销毁已开 Guest，不抹除网页内容 | 手工页同一 Guest、表单文字、scrollY、既有 HMR readyState 原值保留；之后 observe/open 均 `browser_stopped`。在途GET停止后迟到302目的地0请求 |

生产入口：[BrowserPreviews](../../../desktop/src/main/browser-preview.ts)、[URL分类](../../../desktop/src/main/browser-preview-url.ts)、[BrowserControl](../../../desktop/src/main/browser-control.ts)、[隔离DOM操作](../../../desktop/src/main/browser-control-dom.ts)、[IPC sender校验](../../../desktop/src/main/index.ts)、[Rust展示/浏览器桥](../../../src/desktop_display.rs)。

## 修复范围与 pin 生命周期

同源修复只增加一个 Guest 内部 origin 字段，复用原拦截入口，不增加定时器、重试、状态机、配置或依赖。

| 来源/时点 | origin 边界 |
| --- | --- |
| 用户手工建立的页 | 保持原公私分区，可同区跨 origin；不因为审计永久钉住 |
| Agent 精确复用既有页 | 保留原 Guest 与手工状态，不把“复用”当新建 Guest；操作租约仍按现行同源规则执行 |
| Agent 真正新建并派发的 Guest | 初始 origin 在创建它的活跃未停止任务期间保留，初载完成与尚未 observe 不解锁；任务终结或 Stop 自动释放，只限制顶层，不限制区内合法 CDN/WS |
| 用户通过可信工具栏显式地址、刷新、后退、前进 | 按原手动接管入口清除 Agent pin，继续保留分区规则；实测显式地址接管复用同 Guest 后正常同区跨源；公开转回本机显式地址重建 partition，旧 Guest 销毁且新页 direct |
| 关标签/移除项目/工作台释放 | 原有释放路径销毁 Guest，清理独立网页资料 |

Stop不是网页脚本终止器：已派发动作不回滚，已存在页面脚本/WS不因Stop全部终止，已未知的副作用不自动重试。该含义与“不毁手工页”一致。

## 默认网络冲突：已解除

初审依据原始规则曾要求真实 DNS；隔离映射验证 HTTPS/CDN 可用，但当时不足以结案。LC 随后明确要求移除 12 月初遗留的强制直连与逐请求服务端式 DNS/IP 拦截，保留 URL 公私分区和真正沙箱边界，按成熟桌面浏览器做法接入系统网络。

[宿主网络契约](../../contracts/HOST_NETWORK_CONTRACT.md)承认系统网络/用户代理负责合法域名实际路由。Electron public 分区现在使用 Chromium `system` 代理模式（系统 HTTP/SOCKS/PAC 与 TUN），local 分区仍 `direct`；并非将 Rust 环境变量代理解析器再搬进浏览器，也没有新配置、品牌白名单、解析 IP 特例或重试。删除整个 `publicPreviewResolver` 和异步拒绝步骤，保持 URL 字面 IP 分类、已知本地域名拒绝、Chromium TLS/LNA/权限策略、Agent origin 钉住及 Stop。公开分区的字面 IP 分类仍拒绝 198.18/15；合法**域名**解析到 Fake-IP 不再被应用预解析/阻断。

实际网络条件：当次系统 HTTP/HTTPS/SOCKS 开关均关闭，无代理环境变量，TUN 解析为 198.18.0.150；同机器默认配置恢复，无需手工 DNS。真实系统 HTTP/SOCKS 代理与 PAC 未实测，代码使用 Chromium 系统模式，并未模拟声称通过。参见 [Electron ProxyConfig](https://www.electronjs.org/docs/latest/api/structures/proxy-config) 与 [Session.setProxy](https://www.electronjs.org/docs/latest/api/session#sessetproxyconfig)。

按 LC 明确接受：公网域名在用户代理中实际路由至本机可达 TLS 内网服务时，由用户代理策略、Chromium LNA/权限和隔离兜底；不保证 DNS 指向的 IP 一定公开，不构建 SSRF 网关。原审计项已移出 Deferred。

## 新增/保留限制清单（第1项）

以下为本项边界与直接相邻动作契约，不是新增需求。除 origin 生命周期修复及 LC 明确批准拆除强制公网直连/DNS分类外，均保留既有行为。

- **新增落实（续审纠偏）**：Agent 新建 Guest 的初始 origin 只持续到创建它的活跃任务终结、Stop、可信手动接管或销毁。首版把它延长至 Guest 生命周期，确实误伤任务结束后用户点击同区跨源链接；已按绑定身份即时判定失效，不增加监听器或后台状态机。初载与首次观察间的真实越界请求仍为零；任务结束/Stop 后正常点击无需刷新。
- **协议/目的地过滤**：公开仅 HTTPS/WSS；本地仅 localhost、127/8、::1 的 HTTP(S)/WS(S)；拒绝字面特殊/私网 IP、非FQDN/本地域名、userinfo、控制字符/反斜杠、file/自定义协议；两区不能经页面跳转/子资源跨区。TLS不忽略错误，认证/权限/设备/屏幕捕获/下载/弹窗不开放。保留原因是现有不向不可信网页授予本机/桌面能力的契约。拆除逐请求 DNS/IP 分类和 public 强制 direct；local direct 保留，没有品牌或网段例外。
- **URL预算和阅读资格**：通用地址≤8192字符，FQDN≤253；Agent navigate≤2048、tab标识≤256；锚点≤120且限普通标识字符；打开允许最多8个不重复展示/语言/排序/分页参数，普通字符串值≤32、数字分页值1–4位，仍拒敏感/任意查询与跳转参数；公开文档命名空间settings例外保留。refresh/capture/自动公开链接仍沿原更严格阅读资格，不从“可展示”推出“可操作”。没有收紧公开文档参数。
- **动作/结果上限**：每轮4次真正新导航（精确复用不耗额度）；list每页32并提供next_offset，workspace query最多64并标截断；一次一动作、先observe、精确引用/同文档/同来源；Rust单请求4秒，主进程动作最多2600ms，锚点确认350ms；busy提示250/300/500ms不是自动重试。无整轮超时。动作超时只撤动作租约，不销毁页。
- **输入与观察预算**：仅本地普通单行测试输入≤1024 UTF-8字节、无控制字符；下拉前12个原生位置、精确range值、Canvas相对点[0,1)、非零滚轮±600；公开页只读。观察最多24控件（标签100字，选项标签60字）、8段正文各150字、控件7500字节/正文2800字节；DOM探测≤12000节点、抽取≤1200、单片段最多30文本节点，超出标limited/truncated；视口整数≤100000000；Rust浏览器回执≤12KiB。保留为既有有界观察，不代表全部网页内容。
- **截图既有边界（本次未重新验像素链）**：只截已observe且实际呈现的合格Guest；认证/Cookie/表单/敏感输入/iframe/video等拒绝；本机须本任务新Guest来源证明；视口≤150万CSS像素，原图≤600万像素，等比边长依次1024/768/512/384尝试、PNG≤88KiB，改变/停止丢弃，不落盘或跨轮重发。隐藏背景Guest默认640×720仅供布局，不伪造已呈现。
- **中断与未开放行为**：Stop/取消/来源撤销/终态撤回本轮能力；手动暂停撤未派发动作，不积压、不自动恢复；导航废弃旧DOM引用；隐藏/收起/切会话只改显示。Agent没有任意脚本/CDP、真实业务/凭据提交、跨框架、浏览器历史前后退或持续指针；手工浏览本身仍可后退前进、填表。批注相关5条/600字等原能力未改，不以本次边界审计声称重验。
- **接受的残余风险**：合法公网域名实际网络解析由系统/用户代理负责，可能路由至可达 TLS 内网，不承诺 DNS/IP 层隔离；CSP/CORS/TLS/Chromium自身行为仍独立生效；不是通用企业沙箱；正常网页脚本不被Stop整体冻结，已发动作不回滚；仅Mac隔离技术验证，不等于Windows或用户验收。

## 可复跑入口与证据范围

在 `desktop` 已安装锁定依赖及Electron后，给每次夹具一个专用绝对临时根：

```sh
CLEW_QA_TMPDIR="$QA_ROOT" node test/e2e/browser-boundary-audit-check.mjs
CLEW_QA_TMPDIR="$QA_ROOT" CLEW_BROWSER_TEST_PUBLIC=1 node test/e2e/browser-boundary-audit-check.mjs
CLEW_QA_TMPDIR="$QA_ROOT" node test/e2e/browser-open-budget-check.mjs
node --test test/browser-control.test.mjs test/desktop-display.test.mjs
npm run typecheck
```

新增夹具：[启动器](../../../desktop/test/e2e/browser-boundary-audit-check.mjs)、[真实Electron场景](../../../desktop/test/fixtures/browser-boundary-audit.ts)。需要本机`openssl`生成一次性不可信证书；所有profile/证书在退出后清理。启动器输出PID和DNS条件。公网为显式选择，不使离线日常测试依赖外网。夹具不再接受 DNS 映射参数；公网复验走默认网络。可选 `CLEW_QA_ELECTRON_BIN` 仅让夹具复用同版本已有 Electron 可执行文件，不影响网络。

本次主进程单测42/42，URL/公网WS策略回归1/1、原生预算夹具通过（4次新GET/Guest、复用不耗额度、Stop保持）、新审计夹具默认本地与默认 TUN Fake-IP 公网全部通过，含真实 WSS 握手；初审失败与条件化定位证据仍保存。桌面typecheck、`cargo fmt --all -- --check`、改动文件Prettier检查及相对文档链接检查均通过；无Rust公共类型、wire、构建配置或renderer变更。真实系统HTTP/SOCKS/PAC环境、Windows、签名安装包、真实账号与整套可见UI/实际用户按钮链路未在本项重验。

成熟方案对照：沿[Electron安全指南](https://www.electronjs.org/docs/latest/tutorial/security)的sandbox、contextIsolation、权限、导航和窗口约束；[WebRequest](https://www.electronjs.org/docs/latest/api/web-request)承担请求层拦截；[webContents](https://www.electronjs.org/docs/latest/api/web-contents)区分顶层导航和页内路由。只复用现有机制，没有新增浏览器沙箱框架。


## 续审：任务生命周期与浏览权归还

- 真实 Electron 45.5.0 / Chromium 156，隔离临时 session 与双 loopback HTTP 服务；新回归在 666b3f47 复现正常完成后同区跨源页内链接被挡（等待超时），不是仅源码推断。
- 修后正常完成与 Stop，各覆盖尚未 observe / 已 observe：四场景直接点击页内链接成功，同一 Guest 保持、目标服务器实际收到请求；不先点地址栏或刷新。
- 初载完成到首次 observe 之间的异源 302 目标仍为 **0 请求**；Stop 初载中途、迟到 302 仍为 **0 请求**。正常同源重定向与显式手工接管继续成功。
- 单元对照覆盖 open 操作 release 不提前释放 pin，turn_finishing、turn_result、Stop、断连释放；相同 task ID 的后续绑定不能复活旧 pin。正在导航捕获的 origin 同样带原绑定身份，避免租约退出后残留。
- 门禁：Desktop typecheck、生产 build、UI boundaries 全过；shell 217/217、browser-control + desktop-display 43/43；原生 open-budget 通过。默认系统网络公开 HTTPS → RFC Editor、CDN 与 WSS 实测复跑通过，应用 DNS 分类调用为 0；字面私网/回环/本地域名拒绝保持。
- 本次不改网络路由、跨区规则或权限隔离；未验证 Windows 原生、真人鼠标/输入法、真实登录及系统代理切换。真实 Electron 隐藏夹具不等于用户完整 GUI 验收。
