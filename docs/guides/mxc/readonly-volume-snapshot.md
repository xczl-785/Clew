# 只读卷快照：接口、边界与 P0 验证

2026-10-29。应用显式选择此能力，模块负责 Windows/MXC 转换。不包含审批、完整 Codex Profile、glob、卷根写或网络代理。

## 请求与兼容

`FileSystemPolicy.readonly_volume_snapshot: Option<ReadOnlyVolumeSnapshot>` 默认 `None`；`Some(ReadOnlyVolumeSnapshot { policy_cwd })` 添加当前卷的只读快照授权。policy cwd 和 ExecutionRequest.cwd 仅提供卷发现上下文（含 UNC share），不增加写权限。工作区写、元数据只读与 deny 由调用者通过显式路径列表给出。另允许显式 readonly 卷根；卷根 write/deny 仍拒绝。

```rust
use restricted_execution_mxc::request::{FileSystemPolicy, ReadOnlyVolumeSnapshot};
let filesystem = FileSystemPolicy {
    readonly_volume_snapshot: Some(ReadOnlyVolumeSnapshot { policy_cwd: r"D:\work".into() }),
    readwrite: vec![r"D:\work".into()],
    readonly: vec![r"D:\work\.codex".into()],
    denied: vec![r"D:\work\private".into()],
};
```

DTO 无 SDK 类型，宿主默认 feature 不引入 MXC。None 在 JSON 中省略，旧 JSON 可读；旧 helper 的 deny_unknown_fields 会拒绝新字段，不会静默忽略。事实帧版本未变，新宿主随新 helper 交付；失败不能回退为普通执行。

## 转换与错误

1. 先归一化显式对象身份冲突，保留 readonly/deny 收紧。
2. GetLogicalDrives 加 policy/command cwd 的根。省略不能探测的隐式网络根，cwd 卷保留校验。
3. 添加可用隐式只读根，再归一化；保留根并展开当前直属文件/目录。生成只读不覆盖同对象显式写授权。
4. 最终再次归一化对象身份，显式 readonly/deny 继续收紧。

隐式生成卷不可访问、不存在、设备未就绪或断网时可以省略；其他枚举错误失败。显式卷枚举失败一律失败，比上游统一省略不可用卷更严格。生成子项身份无法确认或非 Unicode 时省略；显式路径不能因为这条容错被吞掉。验证/转换发生在原生 spawn 前，helper 返回 Rejected(UnsupportedPolicy)，不启动业务；创建后未确认仍沿用原生命周期契约。错误不带请求中的敏感路径/环境。

## 动态目录：实测修正

Codex 固定 `59cd242d5ea7464c8450b9f50a802ffdba0a7407` 的 policy.rs:391 注释声称卷根不递归、后来新建直属目录不获授权。Windows 26200.9711 + MXC `6cd3d58f05d3447e67109cfb75e042803b843ca4` 实测推翻了将其当作拒读保证的推断：业务 ready 后才创建的卷根直属目录可读，但不可写。

独立 root-only 诊断直接向原生请求增加 D:\ 只读，绕过本模块卷枚举，仅另有 executable/SystemRoot/marker 父目录必需读取，结果相同。不是生成条目误加新目录。主方已确认以实测修正声明：快照描述启动时物化授权集合，不保证新目录必定拒读，也不保证所有宿主动态新增均可读。核心边界仍是广泛可读、仅显式允许写、readonly/deny 有效。新挂载卷和不可用卷恢复不由此推广。

## 验证

- JSON opt-in 测试先因未知字段失败，实现后通过。旧 JSON、只读根允许/写根拒绝、显式与生成枚举错误分流均覆盖。
- 无默认 feature 普通单测 14 项通过；helper-backend 18 项通过；两种构建 clippy -D warnings 通过，fmt 通过。
- 经授权宿主执行 execution 9 项、parent_death 2 项通过；跳过需另设网卡地址的 native_host_interface_network_modes。
- native_readonly_volume_snapshot_and_dynamic_boundaries：D卷仅创建唯一 mxc-p0-* 夹具并清理；根列举、直属文件/目录后代读成功；工作区写成功；metadata只读写失败；deny读写失败；外部写失败；新后代可读；新根直属目录实测可读而写失败；下次执行重新发现。
- 同一夹具验证生成read不压掉显式write硬链接；显式readonly/deny别名仍收紧；junction指向deny目标仍拒读。补junction后再次原生通过。
- native_root_only_dynamic_diagnostic 保存独立根授权证据；旧参数、非零退出、洪泛、取消/超时、后代/父宿主硬退出回收回归通过。

```powershell
$env:CARGO_HOME = Join-Path $PWD 'local/cargo-home'
# 只选择已明确安全、可写的测试卷；不是自动选择任意卷。
$env:MXC_TEST_VOLUME_ROOT = 'D:\'
cargo test --locked --offline --features helper-backend --test execution --test parent_death -- --ignored --test-threads=1 --skip native_host_interface_network_modes
```

未验证：真实 UNC、断开映射盘、新挂载卷、不可探测对象的全部 Win32 组合。错误分流单测不能代替真实断开盘证据。不为覆盖创建虚拟盘或改变 ACL/系统设施。

来源为 Codex mxc-sandbox/src/{policy,windows}.rs，Apache-2.0；固定提交、原始哈希与本地差异见 [SOURCES](../../../crates/restricted-execution-mxc/docs/SOURCES.md)。没有新依赖、后端 revision 或宿主 SDK 依赖；沿用 LICENSE、Codex NOTICE 和 MXC 独立许可记录。
