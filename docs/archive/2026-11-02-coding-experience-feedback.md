# 008真实编码反馈及验收边界

2026-11-02。用户在栈修复后回原thread继续008，转交本机 `C:\Users\Admin\Downloads\结果.md`。本文保留已读取报告的任务相关结论；当前动作归[STATUS](../STATUS.md)，补验步骤见[体验指南](../guides/coding-edits-testing.md)。原报告保留原位，未修改或复制原始日志。以下案例执行结果是用户提供的报告，接手Agent没有独立重跑页面案例。

## 已报告结果

空目录新增7个文件：index.html、styles.css、model.js、app.js、两份Node测试及README。所有项目文件修改均经apply_patch；新增、更新、单次多文件成功，读取/搜索/回读与独立只读审查后补充修正可用。

`node --check app.js`、`node --check model.js`通过；`node --test tests/model.test.cjs tests/adapter.test.cjs`共24项通过、0失败、0跳过。其中10项页面适配测试使用简化DOM/存储替身，不是真实浏览器。普通文本搜索目录成功，指定单文件返回NotADirectory；较大补丁回执diff被截断，需要回读和测试验证。

HTTP临时服务探测超时，原因未确认；浏览器点击、截图、手机布局、焦点及真实刷新存储未验收。本次不把这些缺口归为Harness故障，也不自动扩展为浏览器环境建设。报告未验证get_turn_diff、冲突、部分失败、取消恢复或长驻服务；Delete/Move仍属于008后的Deferred。

## 本轮核对与处置

- 源码确认search_text始终从目录枚举，单文件NotADirectory符合现有实现；原工具声明未明确path必须为目录。本轮只补清模型可见的工具/参数说明与仓库契约，不改变搜索行为或新增单文件搜索。
- 编辑结果有32 KiB输出边界，裁剪时设置truncated；TUI详情追加本地化裁剪提示。exact表达计算精度，不代表有界回执包含完整文本。回读可以核实当前文件，不能补造已经丢失的修改前快照。
- 既有确定性测试覆盖Turn隔离、恢复历史、修改还原、外部前像断裂和部分失败。复跑coding_tools/repository_tools结果为27项通过、0失败，1项原生MXC检查按现有环境条件忽略；不将历史MXC通过计入本轮复跑。

初轮核对只修改搜索说明和验收文档；随后按用户要求补齐下述定向验证，并完成日常debug构建安装。现安装版已包含补充后的模型工具说明；交付不代表008体验已验收。

说明修改后，模型工具接线3项与TUI差异详情3项测试通过；连同上述回归，本轮33项通过、0失败、1项忽略。`cargo fmt --all --check`、`git diff --check`与改动文档本地链接检查通过。该结果不代替真实终端截图/裁剪体验。

## 差异体验结果与验收余项

用户在0467166安装后转交两轮补验结果：三次补丁分别新增a.txt=value=1、改为2并新增b.txt=note=keep、再改回1。第二次补丁后get_turn_diff只含最终value=2与b.txt，第三次补丁回执turn_diff仍表示两个新增文件，a.txt=value=1；回到首次新增内容不抹去相对于Turn开始前的新增事实。随后新Turn首先get_turn_diff得到diff空、exact=true、truncated=false，再回读两个文件均保留。本次未编辑原页面或清理验收文件，diff与turn_diff可以明确区分；报告未触发真实截断。

第三次补丁后因模型请求失败，未在旧Turn内第二次独立查询get_turn_diff；其累计结果已有补丁Output快照，不能用新Turn查询补造旧Turn证据。结合独立查询、补丁快照及既有确定性作用域测试，此限制不阻塞本次差异体验验收，不要求重放已完成补丁。用户转交的是Agent执行报告，不单独视为学习者已完成机制理解复核；真实终端截断的视觉体验仍未覆盖，行为及三语格式化已有前述定向测试，不为此强制新增大型人工样本。

用户随后明确确认三点理解一致：补丁成功不等于测试通过；累计差异只包含当前Turn确认的apply_patch变化；跨Turn清空累计不回滚文件，取消同样不自动撤销已提交写入。用户要求008收口，最终结论见[收口记录](2026-11-02-coding-practice-closure.md)，四项Deferred按STATUS约定重新讨论，未自动实施。

## 三项反馈的定向验证

用户随后明确要求先完成HTTP、截断和搜索三项验证。本轮未更改日常网络权限，也未调用付费模型或修改tempHtml案例。以下取代“仅说明、尚未验证”的阶段性判断：

| 项目 | 方法与实际结果 | 结论边界 |
| --- | --- | --- |
| HTTP超时 | 从案例README和原Thread恢复探测命令及Call 8 Output，确认循环捕获OSError而未保留原因。新增`tests/run_command.rs::native_loopback_http_reports_network_policy_and_reclaims_server`，经真实Agent→run_command→MXC启动Python子服务，绑定OS分配的127.0.0.1端口；deny时服务已绑定，连接被10013拒绝，退出1；同一夹具allow时HTTP 200、内容匹配、退出0。两种策略均communicate回收子服务，工具resources_reclaimed=true | 证明当前MXC deny策略包含回环连接拒绝，原探测的就绪判断混淆了可连接性与服务启动。原始那次没有留下连接错误，不能把10013冒充当时已记录的异常；新测试不等于原页面四个资源已访问或浏览器验收完成 |
| 大补丁截断 | `tests/coding_tools.rs::large_patch_truncates_only_display_while_preserving_files_and_turn_precision`实际新增2500行中英混合文件及末尾第二个文件，输出≤32 KiB、truncated=true、applied、changed_count=2、exact/turn_diff_exact=true；磁盘内容完整，get_turn_diff同样有界且标记截断，随后更新最后一行成功 | 裁剪的是显示结果，未丢弃文件修改；exact与truncated可以同时为true。TUI实际屏幕可读性仍需人工观察 |
| TUI裁剪提示 | `src/tui/patch_details.rs::tests::truncated_success_keeps_both_diff_sections_and_warning_in_all_locales`验证简中/繁中/英文详情投影同时保留本次与累计片段，并显示截断提示 | 验证真实详情格式化函数，不等于跑过终端截图或窄屏视觉验收 |
| 搜索路径 | `tests/repository_tools.rs::search_requires_a_directory_and_read_file_handles_the_single_file`实际调用文件范围搜索得到NotADirectory，目录+扩展名搜索找到目标，再用read_file成功读取同一文件 | 不改变既有搜索行为；补充工具/参数说明，避免模型将path理解为文件路径 |

原生HTTP测试在外层工具沙箱中首次得到backend_unavailable，尚未启动被测程序；随后通过受控提权在原生宿主执行测试，才得到上述deny/allow有效对照。该步骤移除了外层测试限制，CBA自己的MXC限制仍生效；没有将第一次启动失败当作HTTP失败。

最终离线相关回归38项通过、0失败，7项原生环境测试按声明忽略；上述HTTP测试另行显式运行通过（覆盖两种网络策略）。格式检查与diff检查通过。新增四个测试，产品行为仍仅有前述搜索工具说明调整；不以测试完成宣称008关闭。

用户明确要求安装、提交及推送。本轮通过`scripts/dev-install.ps1 -NoPathUpdate`构建安装日常debug EXE及MXC helper，安装位置为默认Cargo bin；安装EXE与`target/dev-install/x86_64-pc-windows-msvc/debug/codebase-agent.exe`的SHA256一致。未改变PATH或日常网络权限。交付提交包含本文、STATUS、体验指南、搜索说明/契约及四个定向测试；不包含原始日志、转储、tempHtml页面或用户报告文件。

本机复跑原生测试：先将MXC_TEST_HELPER设为已构建helper绝对路径、MXC_TEST_PYTHON设为Python绝对路径，再执行`cargo test --offline --test run_command native_loopback_http -- --ignored --nocapture`。夹具在自己的临时目录运行并清理，不使用原案例配置、不请求外网；不可把allow对照改为给日常会话自动放开网络。
