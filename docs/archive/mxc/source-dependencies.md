# 零阶段：来源、依赖与独立交付调查

> 历史资料：本文保留独立剥离阶段的方案、路径与验证语境；其中“当前”“下一步”不是内置 crate 的活动状态。当前结构与构建见[模块 README](../../../crates/restricted-execution-mxc/README.md)，当前工作只看[Clew STATUS](../../STATUS.md)。历史测试数字和旧产物路径不改写成迁移后的新验证事实。

调查日期：2026-10-28。范围：只读静态检查、官方固定提交页面读取；未迁移代码、未下载 Cargo 依赖、未构建、未运行隔离探针。本文不证明运行限制有效，也不是最终第三方许可清单。

## 结论

来源可固定，独立剥离方向有源码支撑，但不是复制一个 crate 即可交付。需要提取权限解析的必要算法、环境传输和 deny-glob walker，并增加独立 helper 的结构化执行事实协议。主要未决项是本机 PSEC 实际能力、完整策略和生命周期实测、Cargo 实际解析/构建，以及最终迁入文件及全部传递依赖的许可证闭合。

不能在零阶段声称所有不确定性已经消失。建议允许后续独立工程的来源固定与编译切片，但运行验收须另有探针证据；暂不实施 Clew 接入。

特别需要保留：固定 MXC 快照 README 将自身描述为 early preview，说明仍存在过宽的 SDK 策略，并警告不能把 MXC profiles 当作安全边界。这个上游声明不等于已证实本任务的显式策略存在同样漏洞，但限制了本项目可作出的保证：夹具结果只能证明已测场景，不能据此宣称通用安全产品级隔离。[固定提交 README](https://github.com/microsoft/mxc/tree/6cd3d58f05d3447e67109cfb75e042803b843ca4#readme)

## 已确认来源

- Codex：`D:\Program\codex` 的 HEAD 为 `59cd242d5ea7464c8450b9f50a802ffdba0a7407`；`git status --short` 无输出；指定执行链文件的 `git diff HEAD -- ...` 无输出。未修改参考仓库。
- 已先使用 CodeGraph 定位；泛化查询返回较多无关符号，后续按命中的 `create_command_args` 与路径定向读取。
- Codex `codex-rs/Cargo.toml:327,328,332` 将 `learning_mode_windows`、`wxc_common`、`appcontainer_common` 固定到 MXC `6cd3d58f05d3447e67109cfb75e042803b843ca4`。`Cargo.lock:318` 起证实固定提交及 `0.8.0` 版本。
- 本机 `CARGO_HOME` 未设置，`C:\Users\Admin\.cargo\git\checkouts` 不存在。仅证明默认 git 缓存未准备，不排除其他人工源码目录。
- 固定提交在 GitHub 可读。最初访问仓库根 `Cargo.toml`/`LICENSE` 返回 404，是路径错误；正确位置是 `src/Cargo.toml` 和 `LICENSE.md`，不是依赖提交丢失。
- Codex 工具链文件固定 Rust `1.95.0`；不能将该版本约束自动当作新工程的最低版本，也未在此证明编译通过。

以下 SHA-256 是当前本地工作树原始字节哈希（可能包含 checkout 换行转换），不是 Git blob 哈希。路径相对 `codex-rs/mxc-sandbox/`：

| 文件 | SHA-256 |
| --- | --- |
| Cargo.toml | `87dbde04916367491bddc5672404247a8dbff739da327b3a52505304f2a0c06a` |
| README.md | `0f0801d971c966f811d1b2241512d489ee0519433be988e4fa61d6e568937e73` |
| src/lib.rs | `31d6bf5734550b6fe035aa44c39d8bb6f03bd8a184930adb1ef5312d969fea34` |
| src/native.rs | `de095174fcf9c2532a343145d08e4cd4bff21fb2d65a386151364387081dba16` |
| src/policy.rs | `e3dc10fbbc20afe4fb785105c0eaff4d2a20437a7353b1c03f90071a2080703b` |
| src/policy_tests.rs | `072fc4fde74bdaa802855765f6a12fbe7d8db3f079a86bdbbf1da9026824fc45` |
| src/transport.rs | `9842024a16abe9e8948a4b147799aa9ce6dede8279c5944ca984468d5b4a1cdc` |
| src/transport_tests.rs | `0dc2b1aa80b625ffede94c491a620935ef5227618521fbbecaa545e7b5e1efd6` |
| src/windows.rs | `815dc8f3dfc44c57336d7415ef4821d5fa7cd290b93cc1c704a671d352669ee8` |
| BUILD.bazel | `2f7c0ea5995d0e7a91909cae7f401d9ae57faf7b2e06ac1951b61c698273b32e` |

## 必要执行链及风险

路径均相对 Codex `codex-rs/`。

| 层 | 源码事实 | 独立交付影响 |
| --- | --- | --- |
| 上层包装 | `sandboxing/src/manager.rs:391–436` 检查可用性、准备代理上下文，以当前 Codex executable 加专用参数替代业务命令 | 必须提供自有 helper 路径和部署规则，不能保留当前 Codex 路径依赖 |
| 专用入口 | `arg0/src/lib.rs:80` 在普通解析前分流；`mxc-sandbox/src/lib.rs:152` 启动 helper | 可提供单独小 binary；不需搬完整 CLI |
| 请求传输 | `lib.rs:44–92` 传递权限、策略 cwd、argv、代理和原始空环境标记；`transport.rs:13–39` 加宿主启动变量、解码清除内部字段 | 迁移有界传输及清除行为；空环境是 SDK 用户 profile 默认语义，并非零环境 |
| 原生执行 | `windows.rs:35–69` 在 helper 再检查可用性，构造请求；`native.rs:19–42` 拒绝 permissiveLearningMode、检查 deny 能力，直接调用 BaseContainerRunner spawn/wait | 不经通用 dispatcher；但外层取消、超时、双路排空和事实协议不在这几个函数内 |
| 严格回退 | `policy.rs:280–320` 明确 `allow_dacl_mutation:false`；普通/托管网络模式有不同映射 | 固定显式禁止位必须保留；不能换成公开 V1 默认转换后仍宣称等价 |
| 结果通道 | `lib.rs:155–159` 将业务退出码透传，将 helper 错误打印 stderr 并 exit 1 | helper失败与业务exit 1在外层不可可靠区分。需要新增独立结构化状态通道；不能靠 stderr 文本猜测。此为任务书要求所需适配，须记录与上游差异 |
| 策略解析 | `policy.rs:136–202` 调用 Codex 权限算法生成可写、可读、拒绝与只读 carveout，后续做路径别名冲突与卷根扩展 | Codex 权限类型不只是 DTO；中立化不能仅替字段后丢失优先级、符号解析或别名处理 |
| deny-glob | `windows-sandbox-rs/src/deny_read_resolver.rs:37–180` 依赖 matcher、windows glob plan、外部 `rg` 和 walker；`deny_read_walker.rs` 独立遍历 | rg缺失/遍历不完整时已有 walker 重建快照；不能删 fallback 后默认无deny。这里是扫描 fallback，与被禁止的权限 fallback不同 |

## 依赖闭包分类

### 直接保留的外部库

固定 MXC Git rev 的 Windows 必要 crate 闭包（依据固定版 manifests 与 Codex lock）：

```text
appcontainer_common
  ├─ wxc_common → mxc_config_contract、mxc_telemetry
  ├─ learning_mode_windows → learning_mode_core、wxc_common
  ├─ learning_mode_core
  ├─ sandbox_spec
  └─ process_security_environment_spec
```

除三个直接依赖外还有上述五个 MXC 内部 crate，共八个。`appcontainer_common` 的 `tier2_bfs` 默认关闭；`wxc_common` 的 microvm/schema-gen 是可选功能，首轮无理由启用。常规依赖包括 serde/json、thiserror、Windows bindings、flatbuffers、widestring、winreg、getrandom，及学习分析/通用模型带入的 same-file、sha2、tempfile、url/cidr等。实际新工程 lock 仍须生成并核对，不能拿整个 Codex lock 当本模块精确依赖清单。[appcontainer manifest](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/backends/appcontainer/common/Cargo.toml)、[wxc manifest](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/core/wxc_common/Cargo.toml)、[learning manifest](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/backends/learning_mode/windows/Cargo.toml)

保留 Codex 的 `tracelogging = "=1.2.3"` 与 `native.rs:16` 的 advapi32 链接约束：manifest明确说明1.2.4在GNU Windows工具链引入OneCore_apiset问题。是否可在特定MSVC-only交付中调整属于后续优化，首轮不改。

### 随模块迁入或中立化的必要逻辑

- mxc-sandbox 实现与相关 policy/transport tests。
- `windows-sandbox-rs/src/environment_transport.rs` 的有界环境块编码、验证和清除；不可依赖整个 windows-sandbox crate。
- `deny_read_resolver.rs`、`deny_read_walker.rs` 中选择范围需要的扫描和失败处理；`utils/process/src/lib.rs:11` 的 Windows后台创建选项可中立实现，不必引入整个 utils crate。
- `protocol/src/permissions.rs` 及 `permissions/windows_glob.rs`、必要路径/别名处理算法，必须沿实际使用的方法提取并带相应测试。该文件本身超四千行且含旧策略适配、schema等非必要内容，不能整包引入protocol以回避边界设计。
- `PermissionProfile` 改成中立策略快照；`ManagedNetworkSandboxContext` 改成中立网络输入；`AbsolutePathBuf`、`PathUri` 的替换必须保留绝对路径验证、Windows大小写/设备路径与对象身份相关行为。不能用裸字符串相等冒充这些语义。

### 明确不支持或不承诺

非Windows执行、PTY验证、后台服务保活、捕获/学习模式、ACL修改回退、完整代理产品功能均不在首轮。请求超出能力必须拒绝。网络 `allow_local_binding=false` 在 Codex wrapper 明确拒绝（`lib.rs:28–40`），不能把仅允许某个代理端口误称为原生loopback隔离；上游实际允许的是IPv4/IPv6 loopback范围。

## 构建资产与交付

固定 MXC 采用旧的分crate结构，不应混入1.0.1合并SDK的构建要求。必要Windows crates使用已提交FlatBuffers Rust绑定；其 manifests没有要求消费方现场运行flatc。PSEC绑定 README说明schema来源与精确生成版本记录于 `external/windows-sdk/ProcessSecurityEnvironment.provenance.toml`，后续获取源码归档时应纳入来源核验。[绑定说明](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/core/generated/process_security_environment_specification/README.md)

`mxc_telemetry` 有Rust build.rs和provider_codegen.rs，生成provider定义；构建环境变量 `MXC_TELEMETRY_PROVIDER_GROUP_GUID` 会改变生成结果，应在复现记录中明确是否设置，不打印用户环境全集。[build.rs](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/mxc_telemetry/build.rs)

静态 manifests没有显示此选定闭包要求部署完整 `wxc-exec.exe`、Node SDK、WSLC/VM或PLM工具。该结论仅针对选定普通native路径；最终仍须通过干净独立目录启动证明资产完备。自有helper和外层生命周期拥有者则确实需要实现并交付。上游BaseContainerRunner依赖系统PSEC API，普通路径的能力检查并不能替代具体策略启动结果。[原生runner](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/backends/appcontainer/common/src/base_container_runner.rs)

## 来源与许可材料

已直接阅读本地Codex根LICENSE完整Apache-2.0文本，NOTICE含OpenAI及Ratatui声明；mxc-sandbox manifest继承workspace许可。已读文件未发现另行文件许可头；最终迁入清单固定后仍应逐文件核对，不能据此宣称所有Codex资产同许可。保留适用NOTICE、完整许可与显著修改记录。

MXC固定提交的 `LICENSE.md` 是Microsoft MIT；已核对的八个内部crate manifests均继承workspace MIT声明。此事实不替全部registry传递依赖或外部schema来源作总体合规结论；最终分发清单必须随新lock补齐。当前仅检查清单中可识别的声明，没有下载并审核完整MXC树中的所有NOTICE或单文件覆盖条款。[固定MXC许可](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/LICENSE.md)、[workspace声明](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/src/Cargo.toml)

## 后续门槛与工作量修正

| 问题 | 当前判定 | 下一证据 |
| --- | --- | --- |
| 固定来源可取得 | Codex本地确认；MXC固定官方文件可读 | Cargo实际获取固定rev及完整源清单 |
| 源码独立化可行 | 有清楚边界，需权限算法切片，非简单复制 | 独立manifest无Codex依赖、独立build/test |
| helper事实协议 | 已确认上游出口不足以满足任务书区分要求 | 小型控制协议与启动失败/exit1/异常断连测试 |
| native限制与清理 | 源码可定位；本调查无运行证明 | 环境报告与受控探针 |
| 许可完整性 | Codex与MXC根声明确认，最终闭包未验收 | 迁入文件、生成绑定来源和lock逐项清单 |

工作量应保留“中大型集成”判断，权限类型切片和helper事实协议是明确工作而非笼统风险。建议先完成独立模块最小编译及结构化启动事实，再扩大策略测试；不要先接入应用后发现无法区分业务失败与后端失败。
