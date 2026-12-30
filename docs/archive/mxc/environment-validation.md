# 零阶段：环境、执行边界与验证计划

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

调查日期：2026-10-28。仅做只读查询与源码分析；未构建、未启动业务/隔离探针、未安装设施、未修改系统权限或 ACL。本文不宣称真实隔离或清理已通过。范围依据本工程 `codex-mxc-extraction-task.md`；应用目前仅为未来接入研究对象。

## 结论

本机具备 Windows x64、Rust MSVC、Visual C++ 工具和 Windows SDK 的基础条件；这些证据不能证明固定依赖能编译，更不能证明 PSEC 可用。当前适合继续完成源码获取与独立构建准备，不适合宣称进入可验收的真实执行。

Codex 包装层显式禁止 DACL mutation，并直调原生 runner，明显不同于前轮公开 SDK v1.0.1 的接口缺口。但固定 MXC 底层源码尚未在本机取得，必须由来源报告解决可获得性与依赖核对后，才能完成该版本无回退和内部 Job 生命周期的完整证据链。

此外，helper 的父死所有权、启动事实协议、网络模式与空环境语义都需要明确设计。复制目录无法自动解决这些问题。

## 只读环境证据

以下来自本轮实际命令输出，没有枚举凭据或完整环境变量。

| 项目 | 观察结果 | 证据边界 |
| --- | --- | --- |
| Windows | `CurrentVersion` 注册表：DisplayVersion 25H2、CurrentBuild 26200、UBR 9711；ProductName 保留字符串 `Windows 10 Home China` | 不凭名称或 build 判断 PSEC / deny capability |
| 架构 | `RuntimeInformation.OSArchitecture = X64` | 不覆盖 ARM64 |
| Rust / Cargo | 两者 1.96.1；`rustup show active-toolchain` 为 stable-x86_64-pc-windows-msvc | 未执行 Cargo 依赖解析、编译或链接 |
| 上游工具链 | `codex-rs/rust-toolchain.toml:2` 固定 1.95.0 | 独立模块的最低 Rust 版本仍待依赖源码与构建确认 |
| C++ 构建工具库存 | `vswhere -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64` 找到 `D:\VS2022`；MSVC 目录为 14.44.35207 | 当前 shell PATH 未找到 cl/link，并不等于工具未安装；未执行编译器 |
| Windows SDK | KitsRoot10 已注册，Lib 目录有 10.0.22621.0、10.0.26100.0 | 仅为存在性，不证明所需头文件/API 与链接成功 |
| CMake | PATH 可找到 CMake | 未核对固定 MXC 是否需要它 |
| Shell | PATH 可找到 Windows PowerShell 与 pwsh 应用别名 | 别名存在不证明 pwsh 实际启动、版本或沙箱兼容性 |
| Cargo 缓存 | 默认 `C:\Users\Admin\.cargo` 只有 bin、registry，未见 git/checkouts | 不排除其他 Cargo home、他处源码或二进制；未作无边界磁盘搜索 |

来源仓库本轮 `git rev-parse HEAD` 为任务指定 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`。本报告读取的 mxc-sandbox、pipe.rs、job.rs、spawn.rs 的 `git diff --name-only` 无输出。`codex-rs/Cargo.toml:327–332` 三个 MXC 包固定 `6cd3d58f05d3447e67109cfb75e042803b843ca4`。固定源码可获得性见来源报告，不用 SDK 1.0.1 代替本版本。

定位先调用 CodeGraph；其查询没有返回 mxc-sandbox 源码，随后定向读取明确路径。以下路径均相对只读 Codex 根目录。

## 源码可确认的边界

| 方面 | 证据与事实 | 对独立模块的要求 |
| --- | --- | --- |
| 禁止 ACL 回退 | `mxc-sandbox/src/policy.rs:288–290` 写入 `allow_dacl_mutation=false`；`native.rs:37–39` 直接 `BaseContainerRunner::spawn`，无通用 dispatcher | 保留两重边界；取得固定依赖后核对其实际分支，不能只凭注释认定内核效果 |
| 能力门禁 | `lib.rs:97–101` 调用 PSEC create/close 可用性判断；`windows.rs:35–39` 在运行前拒绝不可用；`native.rs:20–35` 拒绝 permissiveLearningMode，deny paths 要求 supports_deny_paths | 能力不足必须在业务启动前结束。零阶段没有调用这些 probe，因为 create/close 不是纯查询 |
| argv | `lib.rs:45–51` 保留 `Vec<String>`；`policy.rs:274–277` 调用固定依赖的 WindowsCreateProcess 参数渲染 | 不是 shell 字符串拼接。固定渲染器尚待取得；必须用 argv 回显夹具核验空参数、引号和 Unicode |
| cwd / Unicode | `policy.rs:125–135,278–281` 拒绝空命令、相对 cwd、非 Unicode cwd；`windows.rs:42–52` 拒绝非 Unicode 环境 | 接口需保留这些限制，不做有损转换 |
| 环境 | `transport.rs:13–38` 用宿主非空值覆盖 SystemDrive/LOCALAPPDATA（默认环境时还需 SystemRoot），decode 清除传输字段；default_child_env 时清空传递列表；README 说明空列表触发 SDK 用户 profile 默认环境 | “显式空环境”并不等同最终没有环境变量。独立接口应区分 ProfileDefault 与 Explicit，文档及测试不能把 inherited/profile 默认语义写成空环境保证 |
| 网络 | `policy.rs:229–307` 支持默认 allow、默认 deny、managed loopback；managed 允许 127.0.0.0/8、::1 且 ports 为空；`lib.rs:28–40` 拒绝无代理端口、端口0及 allow_local_binding=false | managed 不是仅允许指定 proxy ports。需明示双向整个 host loopback；只允许代理端口、client-only loopback 或细域名策略不能在此层伪装已支持 |
| 文件策略 | `policy.rs:174–228` 分离 deny、只读 carveout、write，规范化对象别名；`:391–431` 对卷根做启动时子目录快照 | 后续新挂载/新根目录不自动授权。别名、junction/hardlink、嵌套覆盖必须实测，不能只看策略列表 |
| 原生返回 | `native.rs:38–42` 继承 stdio、同步 wait；`lib.rs:155–160` helper 错误与业务 exit 1 共享进程退出码1 | 需独立结构化控制通道或启动握手，不能解析 stderr 猜测启动失败或权限拒绝 |

### 父死与进程树：最重要的未闭合证据

`mxc-sandbox/README.md` 声明 MXC 子进程 suspended 创建、运行前加入 kill-on-close Job，前台退出也清理后代。该声明尚未由固定底层源码和运行证据核实。

不能把 helper 内部 Job 直接当作宿主应用异常退出保证：helper 自己仍可能存活并持有内部 Job。包装层 `native.rs` 仅 spawn/wait，没有父进程监视代码。

可读到的 Codex 通用进程层也不能直接作为严格保证迁入：

- `core/src/spawn.rs:90–116` 的 parent-death 分支仅在 Unix 编译；`:136` 的 `kill_on_drop(true)` 不能证明 Windows 宿主硬退出时发生 Rust Drop。
- `utils/pty/src/pipe.rs:183–205` 明示 spawn 后再分配 Job 的竞争窗口，分配失败退回只保留 PID 的终止方式。它不是本任务“失败关闭”的完整清理证据。
- `utils/pty/src/win/job.rs:51–54` 的默认 Job 带 BREAKAWAY；`:63–66` 有禁 breakaway 创建路径，`:197–212` 有 suspended 创建、assign、resume 的路径。`:176–190` 的 background 包装会 fallback 重启，不能原样迁入严格执行链。

建议：自有宿主 owner 对 helper 使用启动前 Job 纳管、禁止 breakaway、纳管失败不 resume 的路径，并由 helper 持有原生资源；以结构化事件区分 helper 启动与业务启动。这里只提出所有权方向，嵌套 Job 兼容性和底层清理保证仍须固定源码与动态验证。父应用/Worker 取消的事实投影另由生命周期报告处理。

## 后续最小验证矩阵（本轮均未执行）

所有真实操作限制在新建独立夹具根内；只启动自有可控程序，PID 仅作诊断，终止应依赖已持有句柄，避免 PID 重用。正常与失败输出均记录，不以测试数代替覆盖。

| 顺序 | 场景 | 判断证据 / 失败停止条件 |
| --- | --- | --- |
| 0 | 固定源码、依赖锁、许可、helper 构建 | 固定源码不可获取、策略回退分支不明时停止真实启动；不替换成未批准版本 |
| 1 | 不执行 workload 的能力门禁 | 记录 PSEC 与 deny capability；不可用即明确失败，不安装设施、不进入 legacy fallback |
| 2 | helper 和业务启动握手 | 不存在的程序、非法策略、helper 自身失败、业务主动 exit 1 分别可判定；控制通道不可用则不启动业务 |
| 3 | argv/cwd/env | 自有回显程序报告逐参数长度与值；涵盖空格、引号、反斜杠结尾、空参数、Unicode、不同 cwd；环境只报告预设哨兵，不采集真实凭据 |
| 4 | 文件与部分副作用 | 夹具下 allow-write / readonly / deny 兄弟目录，已知成功写后再拒绝；验证内容及结构化 OS 错误，后代重复同样操作；不触碰真实用户目录 |
| 5 | 别名和层级 | 大小写、扩展路径、允许根中的只读子树、junction/hardlink 向 deny 目标；创建链接所需权限不足则记未覆盖，不提权 |
| 6 | 网络 | 先用受控 loopback listener 验 IPv4/IPv6、客户和监听限制；non-loopback egress/ingress 需独立可达控制端点并取得正向对照。无控制端点不能声称断网是策略拒绝；不访问任意公网探测 |
| 7 | 输出与退出 | 双路连续输出超过限额后仍排空；保留量与截断标记可见；业务0/非0与启动失败分离 |
| 8 | 取消/超时 | 在启动前、刚启动、持续写入、后代持管道时取消；观察根与后代句柄结束、输出 EOF、夹具写入停止；超时只触发取消原因，不等同终止确认 |
| 9 | 正常前台退出 | 根退出而后代继续计时/写哨兵，确认后代也结束。不能只看根退出码或读取停止 |
| 10 | 父应用异常 | 专用 supervisor 子进程持有 helper，外层测试进程终止该 supervisor，观察 helper 与工作树全部结束；自有夹具有独立有限期限防遗留。不能以关闭管道替代结束证据 |
| 11 | 构建与部署独立性 | 在不暴露 Codex 路径的运行目录启动自身 helper；所有资产来源明确；普通 PowerShell 与实际 pwsh 都分别验证，后者不可用则记缺口 |

出现失控写入、不能确认进程结束、ACL 变化、策略静默放宽或回退时停止后续真实测试；保存现有结果与副作用事实，不自动重跑。仅有上层超时返回但资源未回收时保持“终止未确认”，不能宣布测试通过。

## 对零阶段与工期的影响

静态调查已把“可能复杂”收敛到固定源码可获得性、helper fail-closed 生命周期、网络能力表达和运行环境四个明确门槛。基础工具链未见明显安装缺口，但编译仍未验证。

零阶段可以确定实现需要什么证据，无法消除真实 PSEC 能力、嵌套 Job、文件别名隔离、网络和父死清理的不确定性。这些只能在源码可追溯、禁止回退路径成立并完成最小独立实现后验证。

工作量最大波动源是固定依赖是否可取得，以及严格 helper 所有权在本机是否可运行。前者未解决时，不应给出确定完成日期，也不宜先铺大范围实现。后者应作为独立模块最早的纵向验证切片，先证明受限创建与可回收，再扩大策略覆盖。
