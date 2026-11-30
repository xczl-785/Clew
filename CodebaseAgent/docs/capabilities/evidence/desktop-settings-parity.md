# 桌面设置与模型接入：Ariadne 对齐

这里记录界面改造的证据，不定义新的接入或授权语义。既有模型配置安全规则见[模型服务契约](../../contracts/MODEL_SERVICE_CONTRACT.md)，独立启动与 CBA 配置存储的证据见[独立客户端](desktop-standalone.md)。

## 为什么替换，而不是补样式

用户反馈的旧窗口显示居中的「设置」弹窗，上面放外观，中间放“管理模型与接入”的居中链接，下面放默认权限和目录；点链接才进入另一层设置弹窗。此前用同一个实现测到了配置、工作、恢复确实能跑，没有直接对照用户指定的成熟界面，测试通过并不说明层级、导航和使用节奏合格。用户提供原图仅作内部观察，原件不入仓。

- **源**：用户自己的 Ariadne 最新远端 `main` `921008a0d42700321e8d81a90f834cccf82f5bf5`（非本机较早的 `885a01d`）。使用实际生产前端和隔离资料观察；关注 `web/App.tsx` 设置到原路由的保存、`web/components/SettingsPane.tsx` 与 `web/styles.css` 的设置视图，及 `web/components/ModelSettings.tsx`、`ModelServices.tsx`、`web/models.css`。未启动真实助理账户或模型。
- **旧版**：CBA `0ff2390` 实包及合成工作区，旧设置和模型管理都是顶层弹窗，功能存在但路径割裂。
- **目标**：直接移植可复用的布局及操作，不改主工作台项目/会话侧栏；真实 CBA 配置、模型与权限含义优先于参照产品。

| 维度 | 可复用的参照 | CBA 保留或有意不同 |
| --- | --- | --- |
| 页面框架、节奏 | 设置为全页目的地，240 px 分类导航，正文 900 px 上限及独立滚动；680 px 及以下切为顶部横向分类；不用模态遮罩挡项目 | 返回之前的工作台状态，不替换 Codex 对齐的项目侧栏；桌面窗口可用区域和本机深浅主题继续独立 |
| 导航及键盘 | 左上返回、选中分类及模型/服务分段，分类支持箭头和 Home/End；进入即可使用模型区，无“管理”中转页 | 只显示 CBA 已有的模型、外观、权限和当前项目。没有新角色、回收、目录编辑、远程账户或用量面板 |
| 列表与表单 | 模型搜索及按接入分组；服务用状态与行，在适合处行内编辑；新增自定义是唯一的这类表单弹窗，标题/滚区/固定底边为同一任务 | 共享默认、真实支持的思考等级要留在模型可找到位置；未配凭据不称已连接。第一次自定义接入和首模型用一笔配置提交，不能假装已建空服务 |
| 验证与恢复 | 反馈就近呈现，取消或退出不会执行工作 | CBA 只允许实测已保存配置且确认目的地，不搬草稿探针、主界面密钥输入、登录、删除、目录自动获取或闲置按钮。现有版本冲突和恢复不变 |
| 界面验证 | 同尺寸同主题看参照、旧版、改版，对齐位置、层级、间距、焦点和操作顺序 | Mac 实包隔离配置／真实 Rust；Ariadne 是实际前端＋隔离数据，不当成 CBA 后端证据。无真实 API、默认钥匙串或 Windows 实机验收 |

## 同态三列对照

下图均为隔离资料，浅色。Ariadne 用正式生产前端和假数据；两版 CBA 均来自实际打包的 Mac Electron 窗口。尺寸一致；名称、模型行操作和提供商数量有意按自身语义，不靠改写图像来凑同态。

| 场景 | Ariadne 921008a | CBA 旧 0ff2390 | CBA 新整包 |
| --- | --- | --- | --- |
| 桌面外观，1330×838 | [参照](desktop-settings-parity-images/ariadne-appearance-1330.png) | [旧版](desktop-settings-parity-images/before-appearance-1330.png) | [新版](desktop-settings-parity-images/after-appearance-1330.png) |
| 同为已有模型，1330×838 | [参照](desktop-settings-parity-images/ariadne-models-1330.png) | [旧版](desktop-settings-parity-images/before-models-1330.png) | [新版](desktop-settings-parity-images/after-models-1330.png) |
| 同为已有服务，1330×838 | [参照](desktop-settings-parity-images/ariadne-services-1330.png) | [旧版](desktop-settings-parity-images/before-services-1330.png) | [新版](desktop-settings-parity-images/after-services-1330.png) |
| 填写自定义接入，680×510 | [参照](desktop-settings-parity-images/ariadne-add-680.png) | [旧版](desktop-settings-parity-images/before-add-680.png) | [新版](desktop-settings-parity-images/after-add-680.png) |

独立视觉复核先发现新版初稿正文穿过窄窗固定页脚、保存反馈推移分段、共享默认卡占据大部分首屏，以及自定义入口在更长列表以下。复修后，宽版导航 240px，已配置模型和服务与参照共享左边线 x304 及右边线约 x1075，反馈不推移顶部；在[680px 模型页](desktop-settings-parity-images/after-models-680.png)默认、搜索和首模型同屏，新增按钮也首屏可达。新增窗宽 560px，滚动只在正文，页脚从约 y438 到 y497，正文不再透出或遮动作按钮。保留 CBA 本机主题与能力差异；保存按钮为桌面描边样式，参照使用填充，两者非逐像素相同。独立第二轮未发现视觉阻塞，不把这一判断扩成无障碍、系统输入法或 Windows 认证。

## 构建与复验

- 最终产品源码 `41bf68b63b1743f97b07697e44f6536896a41d16`；macOS arm64 目录包通过严格本机签名校验。app.asar `bfce842bb4434ffdb71a53b32194062d5a0f714bb84e6f792661ae143bbf6eea`；随包 Rust `544c6c07c80d89640c50ea4c977c7a9968a51e16578ca37306ab6fa93ed86ad6`，与上次完全相同，不用新协议或核心。
- 日常页面路线用 `desktop/src/renderer/settings-route-check.mjs`；注意从宽窗进入设置后再缩窄，返回不可把旧宽侧栏变成阻塞会话的窄抽屉。覆盖 Tab 顺序、箭头/Home/End、当前分类/滚动、焦点回到来源、同时保留草稿/审阅、后台快捷键不可误发；修改共享权限后返回模型，使用真实新版本设置默认和思考，取消提权不改版本。保留已打开表单的原始版本冲突保护，不能靠自动重放。
- 渲染专项还复验模型组/行内编辑、自定义方案取消、缺凭据和真实档位、配置恢复、探测失败、就地返回和真实审批/排队时不操作后台。宿主 21 项和模型 IPC 7 项继续通过；配置/密钥安全在前一交付中分层验收，本轮没有扩大承诺。
- [实包复跑入口](desktop-standalone.md#复跑无钥整包)继续使用 `desktop/test/e2e/desktop-standalone-check.mjs`。两条入口分别从已有草稿和未开项目进入，都是一次性 HOME、未安装 CLI 和空配置，各 5/5。Mac 真窗使用隔离的本机合成模型（选择目录及系统确认按钮由夹具代填），已有服务编辑和已保存连接测试发真的受控本机请求；继续检查真实 Git 修改、关闭重启后同会话归档恢复、返回原工作台。相同冻结包的通用实窗回归另过 8/8，覆盖真实审批与拒绝、大 diff、长输出中并行、队列与恢复；这一套未启独立 CLI 过程。另跑冻结包的模型搜索/密度、上下文（6/6）和选择器（7/7，含隔离 TUI 持锁与同会话接力）全部成功，均为无钥合成工作区。没有跑真实账户、付费模型、Windows 或系统 Keychain 默认库；未获得独立测试账号/VM，不用用户环境顶替。
