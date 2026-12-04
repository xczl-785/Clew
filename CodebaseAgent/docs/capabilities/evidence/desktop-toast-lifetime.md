# 非阻断通知的自动退场

2026-12-04，与运行状态修复分开提交。用户反馈普通 toast 需要手动确认，本轮不重做通知/日志系统。

## 根因与生产者核对

Renderer 只有两处 `.toast`，并非所有内容都应使用同一计时策略：

| 生产者/持有者 | 内容类型（由调用点决定） | 处理 |
| --- | --- | --- |
| `archiveAction` → catalogNotice | 已确认归档/恢复成功 | 默认约 5 秒自动消失，可提前关闭 |
| `removeProject` 成功 → catalogNotice | 已从桌面登记移除项目，历史/草稿保留 | 同上 |
| 冷启动恢复上次会话失败 → catalogNotice | 需要用户选择/重试，原记录未改动 | 明确 persistent，不自动隐藏 |
| `archiveFailure` | 锁冲突/归档失败，原会话内或全局提示 | 原 owner 保留，不转 toast 成功状态 |
| `problem/fail` | 保存状态/投递失败、读取失败、停止结果无法确认、队列达到上限等 | 保留失败与可处理路径，不自动淘汰唯一错误提示 |
| Approval / 会话错误 / Settings 局部错误 | 原审批及错误组件，不是上述普通通知 | 不计时、不代用户确认、不删除真实错误记录 |

原 catalogNotice 是字符串，无 timeout；重复同文也不会建立新的 React 状态身份。现在仅此 owner 使用 `{id,text,lifetime}`。显式成功默认 transient，恢复失败由调用点传 persistent，不匹配文案。每次通知生成新 id，effect 清理旧 timer；即使旧 callback 已进入队列，也只有精确 id 能清自己的通知。手动关闭同样绑定 id。被归档失败占用同一显示槽时不启动成功通知计时，真正显示后才计时。界面退出清 timer，不把通知写入持久会话事实。

## 本次证据

- 真实 Electron baseline 先红：成功归档后的 `catalog-notice` 在 6.5 秒仍可见。
- 定向 timer 单测覆盖同文新身份、旧 timeout 不清新通知、清理后重新计满 5 秒、persistent 不过期。
- `desktop-toast-lifetime-check.mjs` 在隔离 Mac Electron + 匹配 Rust、真实目录/审批通路验证：归档成功约 5 秒退场；同文替换在旧 deadline 后仍在、新 deadline 后退场；主动关闭；真实待审批超过 5.5 秒仍在、文件未变，只在明确拒绝后退出。
- Typecheck/build 与 diff check。未改 Rust，不借此重跑无关核心回归。

Windows 原生和真实用户通知习惯未验。普通计时会受系统挂起/后台调度影响，不承诺毫秒级时限。
