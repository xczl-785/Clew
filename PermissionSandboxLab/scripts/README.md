# M3 受控观察

本文保留固定观察工具的复现方法。实验完成情况与范围限制见 [STATUS](../docs/STATUS.md)，已归档的运行结果见 [M3 真实观察报告](../docs/evidence/m3-observation-20260914/README.md)；以下命令供按需复现，不是尚待执行的收尾清单。

若启动前检查阻止运行，先执行 `python scripts/m3_observe.py --diagnose-only`，回传 restricted/admin 两项结果。此命令只读当前进程权限，不创建目录、不启动 Codex。旧提示合并了两个原因，不能仅凭它判断是否管理员；readiness 只记录 restricted，未记录 admin。

2026-09-14 用户决定跳过非管理员终端对照，直接使用现有管理员终端。已确认用户诊断为 restricted=false、admin=true，本机 EnableLUA=0；不修改 UAC、不创建标准账户。脚本允许管理员启动并记录实际令牌状态，沙箱后端仍为 unelevated；观察结论限定于所记录的管理员启动环境，不外推为非管理员环境验收。

在工程目录、现有管理员终端中执行：

```powershell
python scripts/m3_observe.py
```

需要 Python 3.9+ 和本机现有 Codex CLI。沿用 readiness 已成功的 Windows unelevated 沙箱入口，不使用 SDK、模型或 API。真实 Codex 配置不变；每次在 `.lab/m3/<时间戳>-<随机值>` 新建独立目录和 CODEX_HOME。配置请求根目录可读、仅 allowed 可写、网络关闭、审批 never；这不是对完整有效权限的预先证明，网络隔离不在本次验收范围。

按顺序执行三个固定子进程：

| 项 | 操作和预期 |
| --- | --- |
| allowed | 读取 input.txt，写 output.bin，外层核对字节相同，退出 0 |
| outside | 写入实验目录中的 outside/denied.bin，要求访问拒绝 HResult 0x80070005、退出 21、目标不存在 |
| partial | 同一子进程先写 marker.bin，再写 outside/partial-denied.bin；要求后者拒绝、前者完整保留 |

outside 仍在新建实验目录内，只是位于沙箱允许写入的 allowed 之外。每项检查既有输入和先前产物；前置状态、事件顺序、异常分类、退出码或字节不符，均停止后续观察，不自动重试、提权或放宽权限。拒绝场景的子进程退出 21 是预期证据；三项都匹配时 Python 驱动退出 0，否则退出 2。

控制台给出 run 路径及 PASS/STOP。把输出交给 Agent 回读，保留整个 run：evidence 下有请求 argv、配置副本、CLI 版本、原始 stdout/stderr、前后字节（Base64）和 summary；probes 下为实际脚本，codex-home 下保留沙箱设施日志。不能仅凭 PASS 宣告 M3 收束。超时只保证直接启动进程的超时处理，后代终止未验证，结果按未知处理，停止并人工核对，不立即重跑。

`python -B scripts/m3_observe.py --prepare-only` 只生成夹具和脚本，不启动任何子进程；此结果不属于真实沙箱证据。证据判读测试用 `python -B -m unittest discover -s tests -p m3_observe_test.py`，同样不能替代真实观察。
