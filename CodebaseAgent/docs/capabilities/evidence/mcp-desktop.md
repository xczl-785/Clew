# 通用 MCP：桌面设置验收

当前规则归 [MCP 能力](../mcp-client.md#mcp-005-桌面设置是同一配置入口)。本记录只覆盖设置和它实际使用的共享配置、接入与审批，不把后续 OAuth、资源、图片或第三方服务接入记为已通过。

## 参考与区别

对照公开展示者的实际 Codex 界面：[已配置列表](https://matagi.ai/desktop-install/codex_2.png)、[HTTP 创建页](https://matagi.ai/desktop-install/codex_3.png)、[STDIO 创建页](https://qontex.nl/toevoegen/chatgpt-desktop-add-mcp.png)，功能顺序另参 [Codex 官方](https://learn.chatgpt.com/docs/extend/mcp#configure-in-the-chatgpt-desktop-app)。截图不代表当前本机 Codex 的每个版本。

- 同一设置侧栏中的内页，不另弹模态框；每项放同一约 672 CSS 像素正文轴，沿现有设置壳在窄窗收缩。列表组标题右边添加，服务行右边先齿轮后开关。
- 添加页遵循名称、两类传输切换、相应字段和右下保存的顺序。STDIO 参数逐项、可明确传递环境变量名及相对工作目录；HTTP 只展示当前支持的 URL。不把参考中的插件、凭据字段、推荐和重启按钮做成占位。
- CBA 保留实际需要的一步：保存不启动，检查和选择工具后另开启；替换入口保默认停用，适用的是新建或恢复的工作会话。首次启动本地程序和启用会经本机确认。这些与 Codex 不同，不冒称功能或像素完全一致。

## 实际入口

macOS ARM64 的真实 `npm run dev`，原生 Electron 主进程、真实 Rust sidecar、隔离 HOME/用户数据和项目、假模型及两种受控本地 MCP。未读取真实钥匙串、真实项目数据或使用第三方服务。

| 路径 | 可观察结果 |
| --- | --- |
| 设置与保存 | 空态、内页加入两类服务；Escape 分别从新建返回添加按钮、从替换返回原替换按钮且不写配置；空必填时禁用保存，保存只创建停用项。CLI 读到同一配置、打开列表和保存均没有握手。 |
| 检查、失败重试、并发 | 本机 HTTP 503 可显式重试，原始失败正文没有入界面；正常检查真实发现并关闭连接，不执行工具。检查期间另一个 CLI 写配置使原结果失效，GUI 仅重读，不覆写、不自动重试。 |
| 真实会话 | 只把所选工具声明给合成模型；在原审批卡分别允许和拒绝；服务收到恰好一次真实调用，真实回复交给模型并出现于原持久 Call/Output，退出关闭连接，没有重放。 |
| STDIO | GUI 保存后没启动。生产主进程两次请求确认，合成的「取消」决定没有任何进程启动；合成的确认后，真实 Seatbelt 进程完成 initialize/initialized/tools/list，未调用工具，检查结束实测父/同组子 PID 都不存在。只替换系统对话框的答复、目录选择，没自称人工点过 OS 窗口。 |
| 视觉 | 1080×760 内容区亮/暗及 680×600 暗色实拍；空态、两表单、两条服务器行、实际审批和本地检查详情。保留设置侧栏及主应用切换逻辑。 |

## 复跑

在独立开发仓的 `CodebaseAgent` 目录，`Q` 为专用临时目录，准备相同 lock 的离线依赖和已安装 Rust 工具链。

```sh
mkdir -p "$Q/runs" "$Q/build-temp" "$Q/artifacts"
CBA_QA_DEV_ROOT="$PWD" CBA_QA_TMPDIR="$Q/runs" CBA_QA_BUILD_TMPDIR="$Q/build-temp" \
  CBA_QA_NPM="$(command -v npm)" node desktop/test/e2e/mcp-settings-dev.mjs \
  "$Q/artifacts" "$Q/cargo" "$(dirname "$(rustup which cargo)")"
cargo test --offline --locked --test desktop_data
```

- Dev 黑盒 5 段通过、0 个未处理界面错误，输出 `receipt.json` 和 7 张实际 UI 图。
- 桌面数据真实二进制 26/26：包括读/写零连接、检查私有管道关 EOF 时真实 HTTP DELETE/断开、普通路由不能发起检查、既有归档与模型配置。
- 主程序/隔离模型决策单测 13/13：包括保存版本和来源绑定、拒绝、主文档换代、单一在途操作。
- 原桌面 shell 基线 23/23、TypeScript、Rust fmt 与差异检查通过。
- 范围未含 Windows/Linux 真 GUI、真实模型、真实系统确认手点或产品打包；STDIO 受管范围仍按 [W2 证据](mcp-stdio.md)。
