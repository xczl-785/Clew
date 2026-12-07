# 模型目录公共链路与 Google Vertex AI 治理计划

本文记录在 `fix/wip` 分支上推进的模型接入 UI、Desktop/TUI 公共目录刷新链路、Google Vertex AI 独立改造、文档清洗与根因复盘的分阶段计划。

## 目标与保护边界

- **目标**：消除 Desktop 与 TUI 在“保存服务 → 获取/更新模型目录”上的割裂与繁琐确认，让两端统一具备“保存即刷新 + TTL 后台静默更新 + 随时一键手动刷新”的顺滑体验；随后独立修复 Google Vertex AI 的模型目录来源与截断问题。
- **不变边界**：
  - 密钥隔离不回退（Electron 渲染进程不触碰明文凭据，所有出网目录请求仍经受控端点与作用域校验）。
  - `custom` 服务保持不自动建模型（手动「查询模型」列出候选、由用户选择添加）。
  - `chatgpt_siwc` 保持独立账号面板与授权生命周期。
  - 破坏性/计费性操作保留确认（断开接入、从备份恢复、生成连接测试 probe）。
  - 目录刷新失败或超时始终保留已保存的服务与既有模型，不回滚配置、不篡改默认模型。

---

## 已完成基线（阶段 0）

- 提交 `a71b16e`（`fix/wip`）：
  1. 桌面「服务」接入/编辑由卡片内下拉展开改为居中模态弹窗（`ServiceDialog`）。
  2. 移除 `saveModelService` 保存后的「保存服务连接？」多余确认弹窗。
  3. 清理已配置服务卡片下的「查看模型」按钮及其 `catalogJump` / `focusRefresh` 联动链路与无用词条。

---

## 阶段 1：公共目录链路统一（Desktop + TUI）

### 1.1 Desktop 侧改造
1. **保存服务后自动刷新（两段解耦）**：
   - `saveModelService` 仍只做快速落盘与保存密钥，成功即关闭 `ServiceDialog`（避免弹窗被 25s 网络请求卡死，保证密钥不因目录失败丢失）。
   - 保存成功后，对非 `custom` 且已连接的服务自动触发一次异步目录刷新；刷新中该服务展示加载状态，失败只呈现可重试提示，不回滚服务配置。
2. **清理剩余无意义确认弹窗**：
   - 移除点击「刷新模型」时的「刷新服务的模型列表？」确认弹窗（**保留「刷新模型」按钮本身**，点一下直接刷）。
   - 移除 `saveModelSetup` 的「保存模型设置？」确认弹窗。
3. **修复 `glm_sdk` 错标**：
   - 在 [model_setup.rs](../../src/desktop_data/model_setup.rs) 将官方端点下的 `glm_sdk` 的 `catalogSource` 正确标为 `bundled_reference`（与底层不联网的本地参考目录一致）。
4. **打开模型管理时的 TTL 静默刷新（stale-while-revalidate）**：
   - 打开「模型与接入」时先立即展示本地缓存；若已连接的非 `custom` 服务 `catalogAt` 缺失或距今超过 **24 小时**，后台静默触发一次刷新（不阻塞 UI、不阻止关闭设置页、失败静默保留旧列表，避免打扰）。

### 1.2 TUI 侧同步增强
1. **保留既有能力**：保存内置服务后自动 `start_background_catalog`；`/models` 中按 `F5` 手动刷新。
2. **新增打开 `/models` 时的 TTL 静默刷新**：
   - 在 [model_management.rs](../../src/model_management.rs) 提供统一的 `refresh_stale_catalogs(ttl)` 能力（默认 TTL 24 小时），打开 `/models` 时先秒开旧缓存，对缓存缺失或过期的已连接非 `custom` 服务后台静默触发 `start_background_catalog`。
   - 失败静默保留旧缓存与上次更新时间，不打断用户当前选择与搜索输入；手动 `F5` 仍展示完整加载/错误反馈。

### 1.3 共享通道与并发仲裁规则
- **排他通道**：Desktop `model-settings.ts` 的 `exclusive()` 写锁、`ConfigStore` 文件锁与配置 `version`。
- **仲裁规则**：
  - 同一 `serviceId` 正在刷新时，TTL 静默刷新跳过，不重复发起。
  - 后台/静默刷新不锁死前端整个设置页（不阻塞退出设置或切换标签）；用户发起显式写操作（保存/断开/改可见性）时，优先让显式操作完成，迟到的静默刷新结果经既有 `version` + `scope` 校验自动丢弃，绝不复活已断开服务或覆盖新配置。
  - 多服务保存或刷新推进版本时，沿用已有的同源版本推进保护，避免无故抛出 `version_conflict` / `model_setup_busy`。

### 1.4 验收方式
- Rust：`cargo test` 覆盖 `refresh_stale_catalogs`（未过期不触发、过期触发、同服务去重、失败保留旧缓存、断开后迟到结果丢弃）与 `glm_sdk` `catalogSource` 投影。
- Desktop：`npm run typecheck`、`npm run build`、`npm run test:shell`，以及更新/补充 `model-settings.test.mjs`、`model-service-parity.test.mjs`、`vertex-key-settings.test.mjs` 断言（无刷新/保存确认、保存后自动刷新、TTL 静默刷新不阻塞）。
- 暂不包含：Google Vertex AI 目录内容本身的重构（留阶段 2）。

---

## 阶段 2：Google Vertex AI 独立改造

（待阶段 1 完成并交付后，开工前先对齐以下 2 个关键策略再实施）

1. **Vertex ADC 模式**：
   - 现状：[vertex_catalog.rs](../../src/model_catalog/vertex_catalog.rs) 拉回 `/v1beta1/publishers/google/models` 后，被强制与 6 条静态白名单 [google-vertex-key-catalog.json](../../assets/google-vertex-key-catalog.json) 取交集，导致线上模型被大量丢弃、非列表区域甚至刷出 0 个。
   - 方向：改为以线上 Publisher API 返回的有效生成模型为准（静态资料仅用于补全已知模型的容量/展示名，不再作为成员准入白名单截断线上模型）。
2. **Vertex API Key 模式**：
   - 现状：不发网络请求、不验 Key，直接吐出编译期写死的 6 条 JSON。
   - 方向：核查 Google Vertex Express / API Key 路线是否存在可用的动态列模型接口或校验方式；若官方无列模型接口，则明确更新/扩充参考模型集合策略，并区分“参考目录”与“线上目录”的清晰提示。
3. **验证与交付**：补齐 Vertex 单元与集成测试，单独提交并推送到 `fix/wip`。

---

## 阶段 3：契约与文档清洗

- 同步修订 [MODEL_SERVICE_CONTRACT.md](../contracts/MODEL_SERVICE_CONTRACT.md) 中过时的“Desktop 保存不自动拉目录 / 刷新必须确认”等条款，统一描述 Desktop 与 TUI 的刷新生命周期与 Vertex 目录规则。
- 按需更新受影响的能力文档与测试指引，保持 `docs/STATUS.md` 状态一致。

---

## 阶段 4：深入根因复盘

- 在功能与文档收口后，集中复盘以下问题：
  1. Desktop 与 TUI 为什么在 `save_service` vs `SaveProvider` 处出现双轨分裂；
  2. 过度保守的“保存不联网 + 多层弹窗确认”和“静态白名单截断动态 API”分别是如何演化出来的；
  3. 沉淀防回退约束（避免后续新接入 SDK 再次出现类似 `glm_sdk` 错标或双端分叉）。

---

## 推进与复核节奏

- 遵循集中对齐、分阶段连续推进、每阶段验证通过即提交推送到 `fix/wip`。
- 在阶段 1 与阶段 2 完成后各做一次轻量复核（重点检查共享通道并发、错误隔离与既有功能回归）。
