# 普通终端启动对照成功

2026-09-11，学习者在普通非管理员 PowerShell 从本工程运行 `python scripts/m3_readiness.py`，新建 `.lab/m3/20260911T092845Z-28e439e0/`。Agent 随后读取并归档实际配置、argv、输出字节和结果，没有重跑或修改原始文件。

- request.json：launcher_token_restricted=false；显式 m3 Profile、unelevated 后端、实验 Codex home、仅 allowed 请求可写、network.enabled=false。
- result.json：exit_code=0、timed_out=false、child_started_marker=true、outside_files=[]、input_unchanged=true。
- stdout.bin：`M3_CHILD_STARTED` 加换行；stderr.bin 为空。
- requested-config.toml 和 sandbox.log 保留原字节；日志 START 本身不证明进程启动，但本轮启动标记与退出码提供了实际运行证据。

与 [受限工具环境的失败记录](../m3-readiness-20260911/README.md) 对照：相同脚本核心启动路径和权限配置结构，按约定更换唯一实验目录；前者当前工具令牌只读检查为 true，创建受限令牌报 87；本轮外层令牌为 false，内层启动成功。支持“问题与外层执行环境有关”的判断，不能证明受限令牌是唯一原因，也不能泛化为 Windows 不支持任何嵌套沙箱。

本轮完成普通终端下的启动可用性对照；不等于写入范围或网络限制的运行验收。outside 为空来自尚未尝试写入，不能算作越界拒绝。三个文件观察尚未执行。后续继续使用普通非管理员终端作为外层启动位置，保持内层沙箱与实验权限；下一动作由 STATUS 维护。
