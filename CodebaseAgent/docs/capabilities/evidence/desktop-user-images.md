# 桌面用户图片：复验与边界

入口和现行限制见[本地桌面工作流](../desktop-local.md#对话输入与审批)；变更理由与阶段门见[实施计划](../../practice/user-image-attachments-plan.md)。比较基线为 `e4358d8`。只在候选的 Mac 隔离开发环境使用合成资料，不调用真实供应商或写入用户配置。

## 正常入口与服务

在「设置 → 模型与接入 → 服务」连接 **OpenAI API**（正常安全 API Key 流程）、从「模型」目录确保该服务的模型可见；对话输入栏选 **OpenAI API SDK · Responses** 的 `gpt-5.4`、`gpt-6.2-sol` 或 `gpt-6.2-astra`，空闲时用「＋ → 添加图片」或粘贴/拖 PNG、JPEG，缩略图准备完成后发送。API 密钥可用性、账户能否用所选模型、实际响应与视觉质量仍由真实账号验证；ChatGPT 登录/SIWC、自定义兼容端点和其他模型不支持本波。精确已知模型的图像输入能力依据 [OpenAI 模型参考](https://developers.openai.com/api/docs/models)，不会从“Responses”协议名猜出。未经修改的生产分支 sidecar 验证官方 `gpt-5.4` 的正常配置会宣布 `userImages=true`；同名 Custom 无能力且不启动该轮。此检查不等于发了远端模型请求。

本机前置约束：源文件 16 MiB、8192 单轴、1600 万像素以内；规范化最长边不超过 2048，每张 512 KiB，每次最多 4 张/合计 2 MiB。静态 PNG/JPEG 取实字节类型，处理可识别 EXIF 方向并剥除元数据；不是 ICC 色彩管理、不能保证极小字可读、不是硬 OS RSS 上限。只保存规范化版本，小引用不含原路径，历史预览不代表模型仍看得到。当前明确发送的那轮（含必要工具续步）才携带像素；图片请求不跟重定向，413 不重发；看完已记录旧图要再发需主动添加。还没确认记录的图片留在本桌面进程草稿；已记录而模型失败则从历史再添。

## 四道验收

| 阶段 | 可重复事实 |
| --- | --- |
| 入场、预算和实际请求 | 真未改 Rust helper 接收合成 PNG；GIF 及 16 MiB + 1 拒绝。正常生产 profile 的只读握手测试如上。生产 Responses 序列化在回环以用户 `input_image` 发送，而非工具图或文本 data URI；原 MCP gate 不串、Redirect 被拒。合成 RGBA 缩放保持透明边缘，已限制字节和持久元数据。 |
| 可见、失败后继续 | Mac 实窗选择合成 3840×2160 后显示 2048×1152、真实模型流回环首包约 718 kB 含 1 张，耐久后在原消息中可看。真实 Chromium 粘贴事件发送，回环 413 一次即结束并显示请求过大；同一对话随后文字实发零图片；坏图拖入、纯文粘贴、窄窗和组合事件均单独检查；两张不同实图拖入同一个请求，回环收到 2 张、耐久回执也只有同一个用户事件。 |
| 历史不重发 | 同一 Thread 两轮文字、有图历史按需预览、用户显式再附的纯图、退出 app 后冷开均透过 Electron/Rust 实验。历史仅在进入可见视口时读取小缩略，从未把大图随普通历史返回；新文字请求为零图片，显式再附为一张。存储套件覆盖项目/记录归属、暂存同步故障、blob 缺失/损坏、归档/恢复、永久删除和旧文字恢复。 |
| 压缩与恢复 | 桌面手动压缩失败与之后纯文字、手动压缩成功与之后纯文字都显示原会话且回环收到零旧图（摘要示例 11–12 kB）。Rust 强制自动压缩、取消、检查点恢复与真实 compactor wire 测试覆盖：摘要请求不中途上传旧图；必要的本轮输入保留；失败不安装不可用 checkpoint。 |

Mac 证据为 Electron 45.5 真界面和匹配 Rust，共 14/14 场景，选择器测试替换为返回指定合成文件，不自动点系统面板；粘贴由 Chromium 触发，未读写系统剪贴板；组合键测试不是系统中文选字操作。没有 Windows/实际供应商/真实图片理解或打包安装验收。

## 历史图片的对照与复验

参考为本机 Codex 26.1123.92249 的用户上传图片区：右对齐单行缩略在正文气泡上方；点哪张看哪张，当前消息内切换，不回绕，关闭回原缩略。公开 [Codex lightbox 更新](https://learn.chatgpt.com/docs/changelog?type=chatgpt-desktop-app) 和 [Windows 现场 #64140](https://github.com/openai/codex/issues/64140) 分别佐证大图缩放与图层形态；官方生成图 Canvas 不是本功能，未复刻评论、文件标签、下载或画布。参考是本机静态和公开证据，未打开真实 Codex 用户对话复跑。

CBA 只读派生 PNG 单张最长边 160px、最高 64 KiB，进入视口才向主进程读取；小图查询有界串行；本机队列暂满仍为待加载，仅在缩略可见时继续尝试，不把此事当作缺文件。窗口销毁或内容过期不会转给别的文档。日常历史仍只传引用。查看器只加载所选规范化大图，单图不显左右按钮、多图在本条内切换与方向键等效。适应当前视窗起步，可放大并滚动，Esc、× 或真正点遮罩可退出；不因点击图片/滚动区域或从内容区拖出而关闭。返回聊天保留原焦点、滚动及草稿，独立「再次附加」成功后回输入框，不自动发送；归档只读和缺图不能用此动作。

真实 Electron 对照覆盖 1330px 单图对齐（80px）和 680px 窄窗深主题两图/长图，冷重开仍见实际缩略；故意暂缺同一合成会话的一张 blob，原文字、草稿和同组另一张图正常，查看/换图/失败没有任何模型请求。原先「查看/收起」尺寸按钮与原地高展开已移除；视觉结论不外推 Windows 原生标题条或设备缩放。

## 复跑

从 `CodebaseAgent` 跑 `cargo test --offline --locked --lib`、`cargo test --offline --locked --bin codebase-agent user_image_metadata_tests` 和 `cargo test --offline --locked --bin codebase-agent turn_failure_projection_tests`。从 `desktop` 运行 `npm run typecheck`、`npm run test:shell` 与 `npm run build`。本候选 Rust 库 599 项、桌面 shell 55 项和会话投影 15 项通过；Mac 开发安装授权文件用仿真编译器的安装脚本回归已验。

基线 `e4358d8` 已有部分旧 Rust 集成测试的 `Command::Start` 漏填 `desktop_user`。原样运行 `--test mcp_images_app_server` 仍有 E0063，不记为整套集成绿色；仅在独立副本给旧 MCP 测试夹具补 `desktop_user: false`（不改生产或本分支夹具）后，该组 3/3 通过，覆盖协议门控未倒退。

生产守门可从 `CodebaseAgent` 先运行 `cargo build --offline --locked --bin codebase-agent`，然后 `python3 desktop/test/e2e/check-user-images-production.py target/debug/codebase-agent "$qa"`（Mac/Unix；`$qa` 是已存在的独立临时绝对路径）。下述带界面的回环验收**只能使用隔离测试二进制**，生产版本不存在测试开关。

先构建真实 Desktop 的 `dist`；从 `CodebaseAgent` 将源目录复制到一个**仓库外的全新临时目录**（排除 `target`、`desktop`、`local`），标记后构建独立只读测试工件：

~~~sh
# 从 CodebaseAgent；qa 由调用方设为本地、外部、仅测试可用的绝对目录
mkdir -p "$qa/source"
rsync -a --exclude target --exclude desktop --exclude local ./ "$qa/source/"
touch "$qa/source/.cba-image-qa-source"
python3 desktop/test/e2e/prepare-user-images-fixture.py "$qa/source"
(cd "$qa/source" && CARGO_TARGET_DIR="$qa/target" cargo build --locked --offline --bin codebase-agent)
cd desktop
CBA_QA_TMPDIR="$qa" node test/e2e/desktop-user-images-check.mjs \
  --fixture-sidecar "$qa/target/debug/codebase-agent" --artifacts "$qa/evidence"
~~~

脚本验证 sidecar 的精确测试身份，使用独立 HOME 和约束在 127.0.0.1 的假服务；只有测试副本的 SDK 传输换成本机，守门、序列化、持久化和界面仍走原链。不把这份 sidecar 打进生产包。
