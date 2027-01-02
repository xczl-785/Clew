# 通用 MCP 客户端

## Quick Read

- **id**: `mcp-client`
- **name**: 通用 MCP 客户端
- **summary**: 从受信任的 Clew 用户配置连接明确允许的 MCP 工具与资源，纳入同会话的原审批、调度和持久结果。
- **entry_points**: `mcp.servers`、CLI `mcp`、TUI `/mcp`、桌面「设置 → MCP 服务」、`McpSession::discover`、根会话和受管子会话（含桌面使用的 `app-server --stdio`）；不是 Clew 作为 MCP 服务端。
- **shared_with**: `agent-runtime`、`restricted-commands`、`durable-thread-recovery`、`app-server-stdio`
- **verification**: 匿名 HTTP 实证 · 受管 STDIO 与管理入口 · 真实桌面验收 · OAuth 分层验收 · 会话资源实证 · 类型化图片；合成服务不证明任意第三方兼容。

[网页检索](web-retrieval.md)的固定 Parallel 客户端沿用独立入口。早期范围与设计取舍见[接入计划](../docs/archive/plans/cba-mcp-integration-plan.md)。

## 行为规则

仅使用 Clew 用户明确登记并启用的服务及获准的工具或资源。项目文件、提示、模型输出和服务自身都不能授予权限。配置、诊断、认证、发现和批准调用分别判断；查看配置和只读历史均不启动服务。新增或替换服务见 MCP-001/004/005；实际派发、会话刷新与搜索见 MCP-002/003/009/010。认证和特殊结果分别见 MCP-006 至 MCP-008 及 [Google Workspace](#google-workspace)。

下列 MCP 编号同时标识规则和对应的回归入口。

### MCP-001: 可信用户配置与报告范围

通过用户级 `config.json` 或 CLI 原 `--config` 指定已有配置。缺 `mcp` 当作无服务；使用 CLI 登记 HTTP 服务时默认发现工具，STDIO 登记后仍需显式启用；桌面新增服务的流程见 MCP-005。原有显式工具范围与资源选项照旧。匿名 `streamable_http` 只接受 HTTPS 或明确的回环 HTTP（数字回环或 localhost），不接受 URL 凭据、查询、片段或重定向；OAuth HTTP 另按 MCP-006。macOS 的受管 `stdio` 使用 Seatbelt，Windows 使用安装随附的原生 MXC helper；其他平台可保存配置，受管本地传输报不支持。配置读取和旧历史展示不会联网。未知配置字段向前兼容；坏配置按服务器隔离，保留原始错误行供修复，不丢失其他服务。禁用项和别名冲突不拖垮健康服务。增量上下文的同会话生效规则见 MCP-009。

**Evidence**:
- `src/app_config.rs` — `mcp_configuration_defaults_to_off_and_round_trips_without_a_legacy_migration`；`src/mcp/config.rs` — `McpConfig`。

### MCP-002: 探测、目录与调用归同一会话

根会话和受管子会话开始普通回合时，对已启用、符合当前权限且需要发现的服务在模型采样前握手、分页并绑定到该 Session。HTTP/Bearer/OAuth、用户登记的受管 STDIO 与已就绪的 Google Workspace 运行期均不借用 Shell 的网络许可 `permissions.network`；服务启用、保存的工具范围、认证及调用审批仍是独立准入条件。STDIO 仍在实际文件系统沙箱中启动。Google Workspace 由宿主直接请求 Gmail 和 Drive REST，发现阶段只核对本地授权绑定，文件上传仍需通过项目读取权限检查。不可用、范围之外、取消、新权限拒绝或失效的项不声明为可调用。保留原服务与工具身份，模型侧使用独立、稳定、不挤占内建名称的别名。采样声明与执行目录须保持同一身份和 Schema，配置异常或定义失效不得虚构目标或改绑。发现不读取服务全局指令，也不把服务注释当授权。

Streamable HTTP 接收 JSON 和单次 POST 的 SSE 响应，空预热事件计入传输预算并跳过。SSE、STDIO 在途及 STDIO 空闲时收到协议 `ping`，按原请求编号回复空结果。未声明的 roots、采样、交互等服务端请求返回 JSON-RPC -32601，不执行也不因此断连。兼容 2024-11-05 协议号，initialized/ping 确认接受 200/202/204，非 JSON SSE 心跳按传输预算忽略。HTTP 404 会话失效会重新 initialize，接纳新会话 ID；目录查询可重发一次，业务工具及资源请求绝不自动重放，旧目录撤回后重新发现。HTTP 不另启后台订阅。

工具输入使用通用 JSON Schema 离线编译，不再以少量关键字白名单拒绝标准约束或扩展注释。支持 Draft 4、6、7、2019-09 与 2020-12，省略 `$schema` 时使用 2020-12；保留原定义供模型使用，包括 `x-mcp-header` 等注释。允许省略根 type，实际参数仍必须是对象；数值边界、组合条件、数组约束与本地引用由编译器验证，format 作为注释不强制断言。禁止外部引用与远程元 Schema；单定义上限为 128 KiB、深度 64、节点 4096。普通工具参数上限为 2 MiB，[Google Workspace 长文本工具](local-plugins.md#google-workspace-guided-setup)另有规定。正则仍使用非回溯有界 ECMAScript 引擎（256 KiB 编译预算、64 KiB DFA 缓存），发现与模型声明分别受限。未知注释不会执行任何行为，不承诺任意模型供应商接受每一种 JSON Schema。

探测与运行期复用同一编译规则，不丢弃约束来通过校验。不兼容的已选工具产生有界警告并剔除，其他兼容工具仍可发布；全部已选工具均不兼容时报告 `McpInvalidSchema`，完全没有匹配名称时报告 `McpNoMatchingTools`。插件检查存在部分可用工具时显示 `McpPartialTools` 并列出未接入名称及有界原因/路径。传输、认证、目录完整性和资源预算错误仍按服务边界处理。探测和运行期将超过 2 KiB 的工具说明按 UTF-8 边界截短并加省略号。工具名允许以字母、数字、下划线、点或连字符开头。新启用的通用及获准外部服务默认发现通过校验的工具，可逐项排除或停用服务；旧显式选择不自动扩大，内置插件继续受类别和只读设置限制。发现期按每个服务的总期限、2 MiB 累计报文与单版目录 allow/deny 过滤之后 256 条声明限制资源用量，不限制页数。重复游标使整次发现失败。所选同名声明（包括跨页）全部隔离并计入预算，其他工具仍可发布。探测对每个冲突名称报告一次 duplicate_tool_name，所选工具中有可用项时沿用 McpPartialTools，匹配项全冲突时为 McpCatalogUnavailable，不按聚合模型声明预算裁掉索引条目。工具搜索对原始描述与名称打分，不索引宿主免责声明；模型会话已加载的声明仍有独立上下文预算。服务目录可报告未登录的 Notion 等 OAuth 插件。检查只做发现、不调用业务工具；参数在审批前和传输前均使用同一份已编译规则验证。

工具结果中的内嵌文本资源（包括 GitHub 文件正文）按文本交付；resource_link、audio 与 blob 提供类型、名称或 MIME/字节数摘要，不跟随 URI、不把二进制 base64 灌入文字历史。音频和一般二进制目前不作为模型原生媒体附件。已完整接收的 `tools/call` 脱敏文字投影超过 32 KiB 时返回不超过 2 KiB 的回执，含 `truncated: true`、`originalBytes`、首尾 `preview` 和可用时的 `path`。用 `read_mcp_output` 复核原工具的当前绑定，仅按宿主虚拟路径及 UTF-8 字节偏移 `offset_bytes` 读取，每次最多 32 KiB，按 `nextOffsetBytes` 继续；不引入文件系统授权或额外网络请求。实际会话持有的有界临时文件只保存脱敏文字投影，不含原始 RPC 封套、传输凭据、图片或原始资源 URI。最多保留 32 份和 8 MiB，先入先出，关闭后清理；原绑定失效或已驱逐时明确不可读。恢复历史只保留预览和已读片段，不恢复旧路径权限。留存失败须明示仅能看预览或请求更小页面；单响应传输上限为 16 MiB，超限仍报失败，远端后续页须另按服务参数读取。`isError: true` 保留服务端真实 content 并标为错误，不以通用占位文案替代；与 JSON-RPC 错误或远端结果未知区分，均不自动重试。独立服务器的工具/资源可并行，同一服务器串行；发现、热重载与关闭仍有原子生命周期边界。默认发现期限45秒、普通调用60秒。

**Schema evidence**: `tests/fixtures/mcp/github-tools.json` 固定 GitHub 官方源码的 23 项快照，新规则 23 项编译通过、默认 12 项经真实本地 HTTP 发现和参数验证；不是 LC hosted 22 项抓包，也不代表真实账号或模型联机验收。来源和旧门禁路径见同目录 README。

**Evidence**:
- `src/mcp/mod.rs` — `McpSession`；`src/agent/mod.rs` — `run_turn_steps`。
- `tests/mcp_http_app_server.rs` — `disabled_server_and_unknown_alias_are_non_executing_with_shell_network_denied`。
- `src/mcp/output.rs` — 有界临时保留与切片；`tests/mcp_http_app_server.rs` — `default_app_server_retains_large_projected_mcp_page_for_local_sliced_reads`（小页原样、超限页本地读取、传输超限及恢复后旧引用）。

### MCP-003: 现有审批和持久结果

每次批准只覆盖当前 Thread/Session/Turn/Call、实际连接、服务、工具、参数与策略版本。普通工具按 Codex 的默认策略解释风险提示，服务自称只读不改变宿主权限。仅内置可信服务或用户显式启用 `trust_read_only_hints` 的服务可按这些提示免审；手动第三方与外部插件默认仍审批。可信提示中，明确只读或明确非破坏且闭世界的工具可直接准入，破坏性提示优先；缺少安全提示则审批。更改信任会使旧绑定与批准失效。Ask 交给用户，Auto 交给现有审核器，Full Access 可调用已启用的普通工具，仍受宿主传输许可、沙箱、工具名单及参数校验约束。资源保持独立人工批准，受管子代理沿用父方服务配置和审批策略，各自建立连接、执行工具审批。允许后才由监督 Worker 发送 `tools/call`。结果纳入原持久 Call→Output 和工具执行核算。详见[权限执行契约](../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)。

断连、超时、取消或结果未知均不自动重放，也不保证远端未执行或已回滚。远端原始诊断、认证信息和协议会话标识不进入通常会话、日志或模型。关闭与取消沿实际连接有界清理，撤权后不发新网络请求。

**Evidence**:
- `src/tools/approval.rs` — `authorize_mcp` 与 `prepare_authorized_mcp`；`src/mcp/transport.rs`。
- `tests/mcp_http_app_server.rs` — `http_mcp_discovery_manual_approval_and_history_through_real_stdio`、`production_http_deadline_returns_a_tool_error_without_replay`。

### MCP-004: 本地进程与显式管理

CLI `mcp list` 只读已保存配置；`mcp add` 登记 HTTP 后采用自动发现，登记 STDIO 时仍要另行 `enable`；`set-tools` 可显式收窄到指定原工具名。更换目标会停用、清掉旧工具和资源许可；`disable`、`remove` 也是同一个本地配置事务。不要把认证信息贴到 URL、命令或参数；STDIO 可显式引用允许的环境变量，或在 env_literals 保存普通值；敏感键名（例如 API_KEY、ACCESS_KEY、TOKEN、SECRET、PASSWORD）或值呈现常见凭据前缀时拒绝字面量；CACHE_KEY、SORT_KEY、HOTKEY 等普通变量可保存字面量，敏感值应通过密钥/环境引用传入。配置有并发变更时重新读取，不覆盖别的配置改动。

`mcp check ID` 对已保存的目标做独立、限时的真实握手与发现，可检查未启用服务，但不执行工具、不保存选择、不会让其出现在会话。手动 STDIO 用明示程序（绝对路径或从 PATH 解析）和逐项参数，工作目录不得越过绑定项目；受管外部插件也可使用其受管目录。手动服务与外部插件运行器均在启动前解析实际路径，按 argv 原样传递，不维护上游参数白名单。拒绝 shell 包装、内联执行、明确降低传输安全的参数与非法 argv。进程继承当前文件、目录限制，可按服务需要联网；不得拼接 shell 或在沙箱失败后裸跑。Windows 直接运行 `.exe`；常见 npm `.cmd/.bat` shim 只解析其字面量 JavaScript 入口并用 node argv 启动，不执行 batch 正文，不开放 cmd /c。无法解析的任意 shim 明确报 RunnerUnavailable。Node 服务仍可显式指定 node.exe 与入口。启动即运行该受信任程序，应一并信任它的参数、工作目录与依赖。正常结束或受控取消按实际持有的进程组或 Windows Job 回收，无法确认时报告；回收封锁按 server ID + command/args 隔离，不按共享解释器路径封锁全部服务。stdout 普通启动横幅/空行可忽略，JSON 对象损坏仍报错；写入上限4 MiB，TERM宽限750ms。stderr只保留8 KiB尾部，显式探测失败时返回脱敏诊断，不写普通日志。

本地服务的典型顺序：

```sh
clew mcp add demo -- /absolute/path/to/your-mcp-program
clew mcp check demo
clew mcp enable demo
```

TUI 的 `/mcp` 分别列出保存状态和当前会话实际发布的模型工具；不开连接、不写配置、不把「已启用」说成「已连通」。

**Evidence**:
- `src/mcp_management.rs`、`src/mcp_cli.rs`、`src/tui/mcp_panel.rs` — 同源读取、事务和显示边界。
- `src/mcp/probe.rs`、`src/mcp/stdio.rs` — 独立诊断、实际协议管道和本地组收尾；实际入口核验。

### MCP-005: 桌面设置是同一配置入口

设置页单列「当前会话已发布的工具」：从实际连接读取当下可调用目录，不按保存配置推测、不发起连接或发现。没有当前连接则明确不可读，切会话/配置版本变化丢弃旧结果。该目录不是已经发送到当前模型采样的声明全集；Custom Chat 仍可使用固定 `call_mcp_tool` 声明和宿主 World State 中的精确目标。见运行态证据。

从「设置 → MCP 服务」添加 STDIO 或 Streamable HTTP 服务。保存后仍停用；打开服务详情，显式检查并保存经发现的工具或按 MCP-007 开放资源，最后在列表开启。HTTP 检查无需项目；本地 STDIO 的检查和首次启动仍需绑定已主动登记的工作区。配置允许和会话内实际审批不是同一件事。诊断只说明上一次在该版本的结果，不显示成当前已连接。硬权限、传输适用范围或工作区不满足时不自动提权。

更换入口地址或启动配置需要明确替换，不回填敏感路径、命令参数及环境值；替换后重新选择工具并启用。CLI 同时保存时会重读而不重放旧操作。外部插件安装不启动进程；运行时仅采用与已安装内容和本机授权一致的服务配置。STDIO 的检查与首次启用各有本机确认；检查、启用或调整本地工具范围需要探测时，主进程展示项目、解析后的绝对程序路径、逐项参数、项目或受管插件工作目录、环境变量引用名及随包字面量，经确认并复核登记路径后按项目权限探测。检查取消或主窗口退出请求 Rust 收尾，不把杀掉宿主当作已清理。现有设置、权限和模型接入规则不变，当前会话不会因保存而重启。

**Evidence**:
- `desktop/src/renderer/McpSettingsPane.tsx`、`desktop/src/main/mcp-settings.ts`、`src/desktop_data.rs` — 设置与当前共享配置的映射。
- 桌面实际入口、同态状态与边界。

### MCP-006: HTTP OAuth 显式授权

macOS、Windows 和 Linux 可对已保存的 HTTPS 或明确 loopback HTTP（localhost、127.0.0.1、::1）Streamable HTTP 服务主动选择 OAuth。HTTP 授权无需项目。在桌面点该行的「授权」，或运行 `clew mcp login ID`；保存不打开浏览器，普通模型调用也不打开。有明确配置的既有公共客户端身份时继续使用；否则在服务端声明支持 CIMD 时优先使用[已发布的客户端元数据](../assets/mcp-oauth/README.md)，其次公开动态注册（DCR、native），自动方式不可用时可手工配置预注册客户端。不提交客户端密钥；Linux 使用 Secret Service（secret-tool）并按 ProtectedStore 的 Auto 策略回退到 0600 私有文件。内置 GitHub 使用独立的[设备登录](local-plugins.md#github-device-login)。

授权按回环回调、Issuer、资源、public client 与尝试版本绑定，在独立的本机受保护记录中保存：macOS 使用 Keychain；Windows 使用绑定本机当前用户、数据根和服务作用域的 DPAPI 加密文件，避免 Credential Manager 单条大小上限。授权由系统默认浏览器完成，不经过 shell；Linux 使用 xdg-open，CLI 无浏览器时在本次显式登录中打印授权 URL。UI/CLI 只显示本机授权状态，不显示令牌与授权码。诊断、授权、启用和调用准入分别处理；既有匿名配置不迁移。服务如给出明确 Bearer 挑战，显式检查可以报告需要 OAuth，不自行切换或授权。

配置和状态均不携带凭据，旧尝试不可覆盖新配置或在注销后生效。没有可用授权时不得发送已授权请求，授权和刷新都不主动执行工具。切换端点、注销或新授权会令旧作用域失效，注销是移除本机授权，不替用户登出浏览器或承诺远端撤销。

同一凭据的续期跨窗口串行，取得锁后重新读取最新记录。查看状态不触发续期。OAuth 续期直接使用已保存且绑定的令牌端点，不因重新发现元数据失败打断续期。OAuth 和 GitHub 设备登录在连接失败、刷新超时、响应丢失或服务临时故障时保留原授权。轮换结果不明时停止当前请求，下次需要时再串行续期。服务明确拒绝刷新凭据时要求重新授权。开始轮换不预先清空旧凭据；异常退出后仍保留最后一份已确认记录。调用方取消或超时不打断已开始的令牌交换与保存，也不继续发送已取消的业务请求。保存前核对原授权，注销或换号后不恢复旧凭据。

OAuth 和 GitHub 设备登录遇到 401 时，仅使实际发送的访问令牌失效。有可用刷新凭据时，下次请求可以续期。401、403、断线和取消不重发原 MCP 调用。OAuth 工具执行沿用 MCP-003 的准入规则。

#### 代理与内置插件认证

回环监听和手动本地 MCP 不走代理。托管 Catalog 可保存含查询参数的 HTTPS 链接，日志和错误不回显查询参数。网络层沿[宿主出站网络契约](../docs/contracts/HOST_NETWORK_CONTRACT.md)执行，采用用户网络的标准 DNS/TLS 和代理；HTTPS MCP/OAuth 不再按 IP 范围拦截或维护 Fake-IP 主机例外。OAuth resource/issuer/注册客户端、来源批准和原 credential scope 不变，打开授权页仍由系统浏览器负责。MCP 与 OAuth 不因目录 GET 重定向规则改变自身请求语义。

内置 GitHub 仅在已配置 App 的受支持平台上通过设备登录认证。禁止手填令牌，旧静态引用只供清理，不得参与工具调用。仅可信桌面主进程接收短用户码，验证地址固定为 GitHub 设备页。目标服务或插件的身份、归属及启用状态在登录前和保存时均须有效；无关主题或模型设置变化不打断长登录。令牌只进入受保护存储，与本机 gh 登录独立。刷新限定于当前绑定的活动请求，迟到的 401 不得清除已轮换的凭据。设备登录不扩大工具权限，不自动重发业务请求。任一有效类别组合均请求 GitHub 的 `context` 工具组，仅接纳其中的只读身份查询 `get_me`，其余工具仍受类别和只读设置约束。

**Evidence**:
- `src/mcp/oauth/`、`src/mcp_auth.rs`、`src/model_runtime.rs` — 协议、保护凭据与实际会话接入。
- OAuth 分层验收 — 区分合成协议、平台接入和真实第三方认证。Windows 的 DPAPI 与浏览器接线有定向交叉核查；Windows 本机浏览器、回环和真实服务授权仍需实测。

### MCP-007: 使用已登记服务的文本资源

在桌面服务详情启用「允许会话访问资源」，或从 CLI 执行 `clew mcp set-resources ID allow`（撤掉用 `deny`）。资源默认独立关闭，不需要配置不存在的工具；如果这是已启用服务的最后一项许可，先停止服务再撤回。已打开的根会话和受管子会话在下一普通回合采用绑定配置，模型声明按 [MCP-009](#mcp-009-根会话在下一轮刷新) 处理。显式检查仅显示服务是否声明 Resources，不发资源列表或读取；声明不保证可列出或可读。

会话只在实际协商到资源能力且已有显式许可时提供 `list_mcp_resources` 和 `read_mcp_resource`。列出和读取分别经原逐次人工批准，拒绝不发送。每一页和每次读取均在实际发送前复核保存的服务身份和资源权限，等待凭据或本地进程期间撤权会阻止派发。读取只接收该实际会话列出的资源编号，经同一个已登记服务和连接读取；不接受模型给任意 URI，不打开资源的 HTTP / file 地址、链接或 URI 模板。历史可记录编号供追溯，不持久化有效映射；范围变化、连接结束、认证失效及旧编号不会自动重试。正文可包含多个 contents；可选字段显式 null 视为缺省，接受带 charset 的 MIME 与 JavaScript/YAML/TOML/SQL/GraphQL/x-sh 等文本类型。图片按 MCP-008 验证；可保存文字按普通工具结果交给本会话模型并留于该次调用记录；不订阅或自动注入，也不把服务给出的文字当成宿主指令。

**Evidence**:
- `src/mcp/resource.rs`、`src/tools/mcp_resources.rs` — 已声明能力、按服务隔离的目录引用、逐次审批和真实执行。
- `src/mcp/reload_tests.rs` 的 `saved_resource_revocation_stops_the_next_page`、`src/mcp/tests.rs` 的 `resource_read_rechecks_policy_after_waiting_for_protected_access`。

### MCP-008: 将 MCP 图片作为原工具结果送给已知模型

已批准工具与资源返回的 PNG/JPEG/WebP/GIF 均可本地验证；单图压缩输入至多4 MiB，解码前限制16384单边、32百万像素与256 MiB像素预算。PNG保留容器、CRC、精确zlib长度与膨胀校验；GIF/WebP仅解首帧，不循环动画。超分辨率图等比缩到2048px以内，剥离元数据并重编码PNG；若输出仍超4 MiB，继续等比缩小。每轮最多16张、8 MiB，模型请求仍受独立字节与 token 预算约束；每个结果最多尝试解码2张，失败图产生可见省略摘要，不把原始base64塞入正文。

验证后的原生图片只在当前模型调用中提供，不进入可移植历史、日志或持久附件。普通历史保留图片摘要，不伪装成已经看见图片；恢复后不能从摘要重建原图。当前模型是否支持原生图片仍由既有供应商适配器决定。

首批只对 Clew 固定 OpenAI API 公共地址的 Responses 路径、明确核实支持图像和 Responses 的 `gpt-6.2-astra`、`gpt-6.2-sol`、`gpt-5.4` 发送类型化图片。网关覆写、自定义、Chat Completions、其他模型/接入方式保留普通文本及说明，不能仅靠模型名称宣称兼容；没有新模型设置。实际含图请求不跟重定向。图片留不下时保留正常工具结果和会话。

**Evidence**:
- `src/mcp/image.rs`、`src/agent/tool_batch.rs`、`src/model/history_projection.rs` — PNG 验证、当前轮关联及最终请求。
- 类型化图片实证 — 真请求协议、仅文字回退及未通过第三方真实模型的边界。

### MCP-009 根会话在下一轮刷新

保存绑定配置后，根会话和受管子会话在下一普通回合首次采样前刷新运行时目录，同一 Thread 继续使用。各服务并发握手和发现，每个服务默认独立计时45秒。单服务失败不撤回其他服务，运行时按服务给出错误码，桌面和 TUI 列出受影响服务及原因。未连接或已断开的服务可在下一普通回合重新发现，不自动重放调用。单纯预算不足不会触发逐轮重连。旧会话恢复历史和原 Call/Output，已有有序工具基线可复用。升级前未持久化的历史工具表，从首个可确认的目录建立基线。

收到工具目录变化通知或已授权的资源目录变化通知后，立即停用该连接的旧票据，继续接收在途调用的结果。下一普通回合在同一有效连接上重新列出工具，不再握手或重启本地进程；资源编号须经重新批准列出。发现中遇到变更，从头列出以免混用不同版本的分页，沿用本次发现的字节与时间上限，按新目录重新计数声明。对应回环验证见 `src/mcp/reload_tests.rs` 的 `stream_controls_preserve_result_and_relist_the_same_peer_without_replay`。

配置格式/单行校验错误不销毁上次健康连接；显式禁用、删除与合法替换仍撤回。配置变更先撤回受影响的可调用身份，再回收旧连接，重新发现并复核后才发布；不相关改动保持仍获准的绑定。迟到、取消、无效配置或失去权限的发现不发布。每条连接在统一截止时间内分别记录回收结果。回收未确认的本地目标不得重启，其他连接超时不影响已确认的结果。已发调用和审批归原绑定，重绑后旧票据及单次批准失效。审批前及等待连接所有者后真正派发前，都须复核已保存的同一接入、目标与准入。禁用、移除、替换或无法确认时不发送，即使旧声明仍对模型可见。

模型适配器依据[World State](world-state.md#行为规则)已发布目录与当前路由选择原生增量、固定入口或重建顶层工具。保持历史顺序，不用拼接文字模拟未声明的 Schema。SIWC 和官方 OpenAI Responses 的 `gpt-6.1-sol`、`gpt-6.2-sol`、`gpt-6.2-astra` 可追加声明。由 `additional_tools` 引入的定义可以同名更新。旧顶层声明若变化，当前窗口撤回其执行资格，新定义在新窗口生效。普通 OpenAI API 的 `gpt-6.1-sol` 实测接受了对原顶层工具的追加请求，但调用仍用了旧参数形状。

Custom Chat Completions 的新模型窗口使用固定 `call_mcp_tool` 声明，各会话经 World State 追加 MCP 目录更新。调用按当前目录复核，审批展示实际 MCP 目标和参数，结果归原模型 Call。未走按需发现时，缺少追加能力或固定入口的旧窗口需等新模型窗口才能看到新增或更新的声明。执行层拒绝未声明、撤回和与当前定义不符的调用。GUI 和 TUI 的状态指运行时目录。

### MCP-010: 大目录的宿主搜索

已有会话在下一普通回合刷新工具目录后，只保留仍然可用且声明一致的搜索结果。已撤权或定义变化的项退出当前加载集并释放预算，原会话可重新搜索新版定义。目录缩回直接声明范围时恢复直接展示。历史调用与结果不改写，重新搜索不继承旧审批。现有会话与冷恢复使用相同场景验证，见 `tests/mcp_tool_search_app_server.rs` 的 `changed_catalog_between_turns`。

只有当前请求确实可声明普通函数 `tool_search` 才延迟现有已授权的 MCP 工具。单会话不超过 6 项时沿用已有直接声明或固定分派目录；超过阈值时内建工具不变，`tool_search` 以 `Shared` 并发协调工具声明，支持可选 `limit` 参数（默认 5，范围 1–10），精确原名、标准名及可调用别名优先，关键词按纯 Rust BM25（含 IDF、轻量英语词干归一化与顶层参数属性名索引）排序，不索引宿主免责声明。仅搜索已发现且已授权的目录，不探测额外服务，不是调用，也不提前批准。已装入的固定定义保持会话内可回放；冷恢复包含既有 World State 窗口的会话时，在重新发现后仅对仍获授权、仍存在且描述与参数 Schema 完全一致的既有声明回填会话加载集（仍受总条数与总字节预算约束），不复活已撤销或已变更定义。旧定义若与当前来源不一致则执行前拒绝，不自动切换到新定义。根会话与受管子会话各自维护选择。仍遵守 MCP-002 的单服务发现及独立会话预算；无法声明搜索时保留原有暴露方式。

服务目录公开当前启用范围、状态及可选的受信任有界单行服务简介（来自可信配置或内置/外部插件元数据，不采纳远端服务器未受信任提示词、URL 或凭据）；全部工具停用后从当前目录撤回，不重复发送未变服务；World State 渲染受总字节预算约束，超出时优先保留全部服务名与状态并按需省略简介。GitHub 的 `get_me` 在有效工具集下独立于 Issues 分类；未连接或服务器未实际提供时按实况报告，不推定当前账号身份。传统基于顶层声明的 Messages 路由在追加定义时可按既有规则回退历史文本表示，保持 Call→Output 事实，不承诺签名状态或供应商缓存命中不变。

**Evidence**: `src/tools/mcp_search.rs`、`src/mcp/directory.rs`、`tests/mcp_tool_search_app_server.rs`、各协议合成回环和 World State 差量测试。这些测试覆盖本地回环与协议投影，不能据此推断真实供应商或 Windows 原生表现。

## Google Workspace

内置 Google Workspace 限定固定 Google 端点，由 Desktop 发起个人 Web 客户端授权，Desktop 和 TUI 共用本地授权。JSON 只在表单解析，必须包含精确回调。仅两个客户端字段通过私有登录管道进入宿主。凭据与账号只存于系统保护存储，不入普通配置、诊断、模型上下文或便携导出。令牌失效保留客户端，断开只清本机授权，清除客户端或卸载同时清除本地凭据。

固定 IPv4 回环仅在授权期间监听，使用 state 和 PKCE。取消、超时、配置改变或旧回调不得覆盖现用授权。替换客户端或密钥须验证原账号、已选服务、请求的读写权限和独立刷新令牌。服务选项、写开关、实际授权和会话权限共同限定工具。读请求遇 401 可单次续期重试，写请求不自动重放。Gmail 草稿、发送和回复只使用已批准的显式收件人列表，至少一人，逐个校验地址并按不区分大小写的方式拒绝重复地址，Clew 不另设人数上限。提取附件的 `attachmentId` 最长 8192 字符，普通 ID 仍限 256 字符。邮件内容和附件都是外部不可信数据。旧 CLI 配置不授予任何访问权。

配置步骤与工具清单见[本机插件](local-plugins.md#google-workspace-guided-setup)。

## 协议参考与回归入口

[MCP 官方传输规范](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)规定会话失效重新初始化及请求/通知处理，[工具规范](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)将服务自报注释视为不可信数据。200确认、启动横幅与纯文本SSE心跳是本客户端的兼容宽容，不是声称规范要求服务如此发送。

`src/mcp/tests.rs` 的 `block4_*` 及 image/schema/stdio/transport 同名回归覆盖本机合成协议、隔离配置与纯内存图片。Windows原生shim/Job、真实第三方服务及用户体验仍需分别验证，测试数量不替代这些场景。

## Impact Surface

- 配置和连接变化先对照 MCP-001/002，复验不连接的路径、握手、目录页和正常退出。
- 权限、模型请求或结果变化对照 MCP-003 与原 [Agent 执行](agent-runtime.md) 和[持久恢复](durable-thread-recovery.md)；工具意图本身不是许可或执行事实。
- 当前不提供资源模板、订阅、持久图片附件或内置 MCP 服务安装。
