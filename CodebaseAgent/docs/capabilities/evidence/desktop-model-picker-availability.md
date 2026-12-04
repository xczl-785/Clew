# 工作模型下拉：凭据资格与资料保留

## 来源与修复边界（2026-12-04）

用户现场是「凭据待确认」内两个已断开的 ChatGPT 模型，与另一正常 ChatGPT 分组并存。未读取用户真实配置、凭据、登录态或历史；不能从截图推断两条资料是何时、在哪台机器创建的。

- `desktop_data::view_profiles` 从配置中的 service/profile 生成模型元数据；目录同步可建立这些 profile，默认/最后工作选择只引用稳定 ID，不是下拉的第二份模型来源。目录缓存补能力资料，不等于当前认证。
- 原 `LaunchModelChoices` 已用 `launchableCredential` 拒绝点选，但仍把全部不可用项放进可展开/可搜索的「凭据待确认」。本次移除该展示分支，复用同一资格判定，不改凭据规则或数据。
- 设置「模型」页按 connected service 列模型；「服务」页按已连接/可连接列 service，不逐条列模型。真实 Mac 夹具中旧 SIWC service 在「可连接」可见，没有证明设置页另有丢项。
- SIWC 配置只保存注册引用，模型配置和账号令牌分开。断开会清本地令牌，但按契约保留注册身份、profile与历史；Windows上绑定注册文件缺失也会得到 `SignedOut` 默认状态。因此“账号已断开”不能证明曾登录、主动断开或保存过密码。初次登录失败/取消的尝试只有具备已签发client与经验证身份才进账号列表。
- Mac 的 SIWC状态是 `siwc_unsupported`，不伪造Windows账号能力。`unknown`/读取失败不改称已断开。`protected_configured`/`unverified`仍允许原先的启动尝试，不新增密钥预检、网络探针或自动重选。

原选择失效仍显示名称、实际凭据原因；全部不可用且未搜索显示无可选模型及原管理入口。历史身份、配置、默认和偏好不被过滤删除。

## 发送错误投影

真实夹具复现：已有会话在下一轮本地凭据失效时，Rust已拒发，但旧终态泛化成“模型服务拒绝”。本次沿用 `TurnModelState.error`，只在普通轮准备阶段的明确本地失败投影 `model_configuration_unavailable`。不传内部文本/路径，不按诊断字符串判断。成功 prepare 在HTTP前清除原错误，实际服务拒绝保持原类；不改变Turn、队列、授权、切换或凭据所有者。

## 验证

- 实际 React 组件渲染最小红→绿：不可用折叠组退役、失效选中原因；5项测试覆盖全部已有不可用状态、健康SIWC/Custom/环境/受保护引用、未知不冒充断开、空态及三语本地错误文案。只验证健康SIWC的安全投影，不代替账号登录。
- Mac 原生 Electron + 同源 Rust + 独立 HOME/userData + loopback：健康自定义可选；旧SIWC/无凭据SDK/缺环境不列入，搜索也不暴露；设置服务资料保留。实际选择后完成一轮，再令该选择缺凭据：名称/原因保留，没有其它项被自动勾选；点发送零模型请求、草稿保留、持久历史逐字节不变。
- 同一会话恢复本地配置后，受控服务真实HTTP 400仍显示服务拒绝，未被前次本地错误覆盖；显式选择健康模型后才正常发送。既有历史答案及原模型标签保留。覆盖合成IME、方向键/Enter、680宽度全不可用空态与管理入口。
- Rust `turn_failure_projection_tests` 2/2、`turn_model::tests` 2/2（含失败→成功清旧错误）；renderer session 15/15；shell 55/55；typecheck、build、同源sidecar。
- 与主线 `329d979`（含 Slash 修复 `e1f2fdb` 及已验收项文档清理）正常合并后，重新通过 typecheck/build/同源sidecar、Slash/@/$ 真Electron四组、上述模型E2E、STDIO preflight、组件+session 20/20、shell 55/55、Rust投影/prepare/账号资料作用域共5项。STATUS只新增本项，不恢复主线已关闭事项。
- 证据保存在开发区忽略目录 `local/qa-model-picker-disconnected/`；不提交fixture HOME或账号数据。旧包的不可用组/共享默认布局脚本属于历史对照，本次现行回归由下列入口承接。

```sh
cd desktop
node --test test/model-picker-availability.test.mjs src/renderer/session.test.mjs
npm run typecheck && npm run build && npm run sidecar
CBA_QA_TMPDIR=<独立绝对临时目录> node test/e2e/desktop-model-picker-disconnected-check.mjs
```

Windows原生账号授权、真实在线ChatGPT目录/断连、系统级IME与用户原现场尚未实测。用户复验：正常ChatGPT组仍在；断开旧条目不再出现在工作下拉；若原选中失效，应明确提示，不应自行换到正常账号发送。设置服务“可连接”保留记录是既有生命周期，不在本次删除或迁移。

## 同名模型的显示与身份

正常候选只显示模型名。同一可用服务组内重复的名称才补充真实模型标识；同标识可用协议区分，连协议也相同则用组内稳定编号。按服务分组已经能分辨的模型、不健康凭据项和隐藏项不使全局名称追加内部 ID。搜索兼容原模型、服务及配置引用，但候选展示不露本机生成的进程号或创建时间。用户选择仍写回原精确 profile ID，路由和历史引用不变。

Mac 真 Electron/Rust 夹具验证了跨服务同名、同服务同名、两条完全同路、SDK、隐藏和缺凭据，及键盘/鼠标写回精确原选择；真实 ChatGPT OAuth 与 Windows 不在本次验收范围。
