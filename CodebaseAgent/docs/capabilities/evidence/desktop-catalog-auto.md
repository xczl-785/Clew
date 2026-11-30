
# CBA Desktop：简化会话侧栏和自动发现

本轮补在 `feature/cba-desktop-gui`，不改变 TUI/CLI 或归档契约，不合主线。已去掉只有项目展开时出现的「会话」「已归档」「刷新会话」一行。恢复仍可从已有的**项目菜单「查看已归档会话」**进入，原 ID、历史和权限不变。去掉会话行与对话标题两处「从桌面侧栏隐藏」及其搜索选项；旧桌面偏好仍可读写保存但不再令会话消失，不迁移为共享归档。图片外的工具不随意删除。

## 参照与实际实现

[Codex 产品介绍](https://openai.com/index/introducing-the-codex-app/)确认桌面复用已有 CLI/IDE 会话历史。[公开 App Server 协议](https://learn.chatgpt.com/docs/app-server#list-threads-with-pagination--filters)定义已保存目录的主动查询和[同一服务连接的事件](https://learn.chatgpt.com/docs/app-server#events)。[Codex 本地 CLI 文档](https://learn.chatgpt.com/docs/environments/network-file-systems#2-stop-codex-on-every-host)也区分复用同主机服务和独立运行。由此不能推断闭源 Codex Desktop 如何监听另一个独立终端：窗口聚焦、项目切换、文件监听或周期扫描的具体实现未公开。下面是 CBA 自己的选择，不冒称搬了同一机制。

CBA 保留冷启、重聚焦与项目导航查询；窗口可见时另有每次完成后约 4 秒的单飞只读目录探针，不依赖人工按钮。它只枚举受管根最多 1024 个目录条目并读取真实分区的目录元数据，当前项目只观察自己的分区，不扫描 Git 或读聊天正文、不开写者、不创建目录，无 daemon。内容变化才重取现有只读列表；变更后复核一次防文件首写时序。选中会话的归档状态走已有受管头和 marker，不重放整个日志。过期响应不动当前会话、草稿或正在运行的请求。既有会话单纯追加正文未改目录时不承诺即时重排，重新导航会读到新顺序，也不是跨客户端实时合并消息。

## 独立验收

产品冻结 `80dcbf5`；实际 Mac arm64 目录 `app.asar` SHA-256 `16abc7b1d3faf62a7cc9c2df0773afcbf0d31f8e4fa9a389034e23cb933d9b93`，深度 ad-hoc 签名通过。隔离真实 TUI+Electron+Rust 与合成模型 **14/14**，未点击手动刷新。Rust 桥 13/13、宿主 17/17、渲染专项 9/9、TypeScript 和打包通过。

- 持续可见的同项目新增约 1.4 秒；真 TUI 先留下空分区，等待 5.2 秒不出现，进程首次持久写入后约 3.4 秒才发现且不重复。外部归档和恢复约 3.3/4.0 秒，历史、草稿及写权不变。
- 测试在 Electron 暂扣已返回的真实旧 Rust 目录响应；独立真 TUI 写入另一个会话并结束，然后注入一次可控的 focus 信号并放旧响应。约 4.1 秒自动出现一条新 ID，另一个会话仍真实流式，当前选中和原草稿没变，未额外发模型。详见[合成实窗证据](desktop-lifecycle-images/07-automatic-discovery-keeps-background-writer.png)。
- 冷启、原 ID 直接发送、占用失败保留草稿、归档跨重启只读、移除项目后外部写入也不自动复活、显式重开保留 Git/草稿都回归通过。
- 重新变为可见的场景真机已观察自动发现；远程图形会话没有可信的独立 OS focus 事件，并发组的 focus 是测试注入，不能冒称验证了 OS 激活。Windows、真实用户账户/会话未测。

复跑沿[生命周期入口](desktop-lifecycle.md#复跑)，换为本阶段 `release/catalog-auto` 打包目录和匹配的独立 CLI；仓库驱动包含 14 个步骤及注明的 IPC barrier，用专用临时夹具，不使用原数据或依赖刷新按钮。
