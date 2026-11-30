# 模型接入对齐：能力、边界与复验

2026-11-30。CBA 基线 `b1d17ec50a663f94a9fd65c9729a5e6b49ba0b61`；Ariadne 只读源 `921008a0d42700321e8d81a90f834cccf82f5bf5`。本轮由新团队独立读源，不承接旧对齐结论。仅在 `feature/cba-ariadne-models-astra6` 交付，不自动合入主线。

## 实际能力

- 固定 OpenAI 等服务：连接 → 同卡片掩码 API Key → 保存服务。没有模型也能成功保存，不强塞首模型、名称、端点或环境变量表单。
- 保存凭据与读取目录分开。目录失败仍保留已连接、真实零模型/已有模型，服务行说明并可重试，不要求再填 Key。
- 模型页按服务分组，支持真实目录、搜索、可见性。CBA 已有手工添加、编辑、测试保留在折叠的「手动管理模型」中，不把它混进首次连接。
- 自定义服务顺序：名称、端点、协议/方言、模型 ID、API Key、思考等级、容量；默认 Responses。草稿取消/失败/版本冲突沿既有边界。
- 已有服务可更换密钥、编辑、显式刷新、断开、调整可见性及移除自定义服务。既有 env 可原样保留或明确改为 Key，不提供新建/改绑 env，不做自动迁移。

## 分层与保护

`ModelManagement` 显示源组件形态；`ProtectedKeyField` 只给宿主发送目标、位置、焦点、主题及状态。真正 password DOM 在 sandboxed `WebContentsView`，没有普通 `window.cba`，不许网络、任意导航或新窗口。

主进程以仓库、配置版本、服务身份、backend、规范化端点绑定私有字段。取消、页面切换、重载、过期挂载销毁瞬态；失败保留私有草稿，成功清空。字段挂载带顺序票据，旧异步结果不能恢复已取消输入。秘密只走已验证宿主→sidecar 私有管道，不进入主 renderer、普通 DOM IPC、配置正文、日志或错误。

Rust 新增 service-only 保存及已有能力适配：`saveModelService`、`modelServiceAction`、`setModelVisibility`、`probeModelSetup`。配置 CAS、共享影响确认、目的地确认、受保护存储和既有模型生命周期仍有效。桌面读取不触发账户轮询，也不为读目录状态枚举所有凭据。

## 明确差异，不假称逐像素/逐行为相同

1. Ariadne 保存后自动请求目录；CBA 仍在显式确认目的地后刷新，不为对齐取消现有网络边界。保存不代表 Key 已通过厂商认证。
2. 手动模型管理是 CBA 保留能力，不冒称来自 Ariadne 固定服务页面。
3. Ariadne 部分高级编辑有 env 入口，本轮按用户要求去掉；旧 env 运行兼容不变。
4. Mac 行内输入由原生隔离视图承载，有小于 1px 的 DIP 取整；源图与实包对照需同时看主层与私有输入层。Mac 最小内容宽680px，因此窄窗采用680×800对照。
5. 账号专有连接、其他 Codex 设置、安全/权限和 Windows 发布不在本次范围。

## 已验证 / 未验证

| 层级 | 证据 |
| --- | --- |
| Rust 真实适配 | 24 项 desktop_data 集成通过：零模型保存、loopback目录成功/空/失败、无重定向、版本竞争、隐藏/删除、拒绝账号及危险端点、草稿测试不持久化密钥。 |
| 宿主与私有输入 | 23 项 Node 测试通过；包含保存失败不假成功、仅私有 frame 可回 Key、字段生命周期/主题/焦点、取消/被替代异步挂载不能复活。另有隔离 Electron 私有输入烟测10项。 |
| Renderer | 9组 GUI 回归：源字段顺序、零模型、目录重试、手工模型、取消、冲突、旧env；这是 renderer fixture，不是系统凭据证明。 |
| 实际 Mac 包 | 实包复制品 + 独立 HOME/user-data/TMPDIR，仅复制品 sidecar 换成拒绝非 FAKE 凭据的 fixture；实际主进程、preload、renderer、隔离输入未替换。关键路径与宽/窄截图见下方 manifest。 |
| 独立视觉审阅 | [源组件与实包矩阵](model-connection-astra6-audit.md)，实际源码组件不改、假API，不用手写参考UI冒充原版。 |
| 未覆盖 | 真默认 macOS Keychain 写入/读回、真实厂商目录/生成、Windows。没有读取用户真实凭据、配置、历史，未调用收费模型。 |

## 本地编译与已有 Mac 包证据

用户最后指定直接本地编译，不再继续打包。下列命令及分支名为当时的操作记录；该分支后续已合主、旧工作区已撤销。现行启动见[桌面入口](../../../desktop/README.md#从源码运行)。本轮历史入口为：

```sh
cd '/Volumes/新加盘/dot/AgentLab-cba-models-astra6/CodebaseAgent/desktop'
npm run dev
```

末次源码修正已去掉目录失败的页顶重复错误，只保留行内；renderer 9组回归与类型检查重新通过。下列包证据早于这一处呈现修正，不宣称它与最终源码逐字节相同。不主动关闭用户正在运行的 dev。

已验证包位于本工程（保留作验证证据，不是最终交付方式）：

`desktop/release/astra6-model-parity/mac-arm64/CBA Desktop.app`

在 `CodebaseAgent/desktop` 执行（必须显式提供隔离临时目录）：

```sh
CBA_QA_TMPDIR='/Volumes/新加盘/dot-tmp/cba-models-astra6' \
node test/e2e/model-services-packaged.mjs \
  --packaged 'release/astra6-model-parity/mac-arm64/CBA Desktop.app' \
  --artifacts '/Volumes/新加盘/dot-tmp/cba-models-astra6/recheck'
```

脚本复制包、改复制品的 fixture sidecar、隔离应用数据、仅输入假Key、自动关闭并清理副本。**不要直接打开生产包测试虚构 Key 的系统存储**。真实系统存储是独立待验事实，未被 fixture 替代为“通过”。

最终核心图、分层 bounds、校验指纹与可打开的并排页在相邻 `model-connection-astra6/`；页面明确标注分层组合并非 OS 全窗原始截图。一般构建命令见 `desktop/README.md`；本轮不替换用户已安装应用，也不合入主线。
