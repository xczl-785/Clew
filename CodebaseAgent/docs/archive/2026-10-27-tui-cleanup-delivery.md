# 公共反馈、F2/F3退役与弹窗关闭技术交付

本记录只描述本次技术交付与验证边界；当前进度见[STATUS](../STATUS.md)，已确认范围见[渐进方案](../architecture/observation-retirement.md)。主Agent独立实施，没有委派实现任务。

## 交付行为

- 输入校验、未知命令、提交拒绝即时进入公共消息区，保留草稿；长错误直接滚动阅读。删除输入框旁独立反馈槽和F3全文入口。本地消息不进入模型History或持久Thread。
- 删除F2/Shift+F2/F3、自动侧栏、窄屏替换正文、专属焦点、鼠标区域、偏好、时间线投影、详情与元数据渲染及其无用文案。正文始终占用完整body。删除只服务聚合面板的模型身份格式化链路，既有模型/配置页信息保留。
- 保留RunObservation/Trace、主对话工作过程与工具详情、容量计量、Queue/Steer及持久恢复。恢复修复动作以公共本地提示承接；不增加模型上下文或新的持久事件。
- Esc先返回/关闭当前弹窗、内部编辑/确认或候选；前台层消失后，下一Esc才取消Turn。EventReader等待UI发布前台归属，候选同步不依赖绘制；Skills命令的页面变化在确认下一输入前完成。
- 其余快捷键和运行中slash命令分发未纳入本次变更；不提交或推送Git变更。

## 验证

阶段一先复现公共消息缺失，再迁移实现；355项TUI回归通过。阶段二先复现F2改变正文区域，再退役侧栏。阶段三先复现Skills关闭同时取消，再统一前台归属；快速连续候选/设置按键另有回归。

最终 `cargo test --offline --workspace --no-fail-fast`：**1001 passed / 0 failed / 17 ignored**，退出码0，无编译警告。测试进程的LOCALAPPDATA指向隔离目录，未改变用户环境；未调用真实模型。原始输出保留在本地 `target/cleanup-final.log`。早期完整回归暴露的旧文案测试、模型身份展示断言已更新，默认日志目录不可写问题以隔离测试数据目录解决。

`cargo fmt --check`、`git diff --check`通过。显式执行 `export_reference_renderings -- --ignored`通过，重新从最新TestBackend单元格生成图片并检查宽窄布局：

- [150列正文全宽](../assets/2026-10-27-tui-cleanup/wide.png)
- [40列压缩失败状态](../assets/2026-10-27-tui-cleanup/narrow-warning.png)

历史截图保留原历史意义，不作为本次界面证据。TestBackend与导出图不等同真实宿主终端体验。

使用 `scripts/dev-install.ps1`完成隔离构建安装，再以 `-SkipBuild -NoPathUpdate`更新现有日常程序。安装目标为 `C:\Users\Admin\.cargo\bin\codebase-agent.exe`；安装文件与开发构建产物SHA256一致。用户真实使用与理解复核尚未确认。
