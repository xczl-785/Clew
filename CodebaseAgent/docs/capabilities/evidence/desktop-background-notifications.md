# 桌面后台通知：参考与验收边界

## 可见参考

- [ChatGPT Learn：桌面通知](https://learn.chatgpt.com/docs/notifications#configure-desktop-notifications)列出回合完成的关闭／仅后台／总是，另有审批和问题开关；操作系统许可独立。这一页也涵盖网页、终端及 IDE，但不是本地桌面的验收证据。Mac 本机安装元数据核对到 `com.openai.codex` 26.1120.50957 (30866)，只说明该应用声明了横幅样式；未打开用户窗口、读取个人偏好或查看通知历史，也未核实本机 Codex 的默认值、通知正文或点击落点。
- [CBA 依赖的 Electron 45.5.0 Notification](https://github.com/electron/electron/blob/v45.5.0/docs/api/notification.md)为主进程提供本机通知与实例点击事件。macOS 原生通知需要代码签名；系统是否允许或显示不能从构造成功推断。[Windows 平台条件](https://www.electronjs.org/docs/latest/tutorial/notifications#platform-considerations)另涉及开始菜单及通知应用注册。两边都不以 Node/Electron 测试替代实际系统许可及横幅。
- CBA 此次取「仅后台」和「完成／待审批」两种事实，合为一个本机默认关的开关。不复制云通知、独立提问能力、声音配置、退出后启动或其他 Codex 专有行为。

## 测什么

动手修改前区分三层：策略单测注入结构化帧和固定投递器；实际 Dev 检查真正 Rust、独立 Electron 窗口和隔离合成数据，并用测试拦截出站替代通知中心；第三层需要符合目标平台签名/注册并获系统允许，从真实 OS 横幅点击。前两层不能证明第三层。复验不更改用户日常 CBA、系统通知权限、项目、真实模型或账户。

## 实现锚点

- `desktop/src/main/background-notifications.ts::BackgroundNotifications.observe` 只消费已完成身份握手的实时 Peer；成功要有同一线程、会话、轮次的正序终态及最终完成结果。真实 Ask 可先于开始 Trace，不以 Renderer 文案、历史或请求接纳判断成功。轮次去重与通知窗口对象按 Peer 隔离；答复、终态、释放或停用会撤掉过期路由。
- `desktop/src/main/index.ts` 从真实焦点状态判断后台，包括同一 App 自己的活动弹窗；只构造固定静音提示。用户点通知时重验已登记工作区及持久线程后才聚焦并传入仅供导航的目标。普通界面仍管审批和发送。正在编辑设置或使用独立弹层时不自动丢编辑或判定。
- `desktop/src/main/store.ts::DesktopStore.setBackgroundNotifications` 是独立布尔写入；未设置或坏值视为关。旧的草稿保存及关窗快照不能覆盖它。首次保存开关只改桌面本地状态；不主动请求系统权限。

## 验收

本次通过桌面类型与所改源码格式，通知策略／保存与既有传输回归合计 **33/33**。其中纯策略覆盖可靠顺序、取消/失败、重播、假身份、提前 Ask、失效审批、冷启去重与偏好存储，不冒充系统行为。隔离 Chromium 补验设置写入成功／拒绝、持有焦点、弹层／输入法保护和只读导航。

实际 macOS `npm run dev`、真实 Rust、两个合成项目及本机 loopback 服务完成 **5 组检查，进程退出 0**：

1. 新状态默认关闭；真后台完成也不提醒，后续打开开关不补发。
2. 开关开启后，主窗口获焦或 App 自己的原生模态窗口获焦都不提醒。
3. 窗口实际隐藏且本 App 无聚焦窗时，真实完成只调用一次通知；测试触发实例 click 后，主窗口自行恢复可见并重新获得焦点，定位另一项目的原会话 ID；重读历史不重播。
4. 真实待审批只出现固定静音文字。没有正文、项目／会话名、路径、ID、工具或审批细节，没有系统回复／批准按钮。[点击回调后](desktop-background-notifications/01-native-click-returned-to-pending-approval.png)仍是原待审批，未发送、未批准、未写文件。
5. 真实 Rust 回合失败不误报完成。开关写入本机桌面状态，Git、模型配置和仓库内容不变。[设置位置](desktop-background-notifications/02-opt-in-in-general-settings.png)。

复跑入口为 `desktop/test/e2e/desktop-notifications-check.mjs`：按文件首部给出隔离临时目录、Rust 工具链及离线依赖缓存，再从独立开发区执行。测试观察真实 Electron 通知对象与焦点，只拦截本进程的 `Notification.show`、模拟实例 click，原生选择器也只模拟返回值。不调用 macOS 通知中心、不申请或修改 OS 权限。**没有验证系统横幅、通知中心系统点击、签名/安装版或 Windows 注册与投递。** 不把系统可用性检查当成授权或用户已看见。
