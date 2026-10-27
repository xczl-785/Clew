# 输入区状态行与终端标题

用户确认移除顶部整行，将项目、模型与上下文集中到输入框上方，并使用终端标签页辨认项目和会话。主Agent独立实施，未提交或推送。

## 结果

- 正文从顶部开始；输入框上方左侧为低亮度项目短名，右侧为模型、思考策略和容量。无测量不占位，窄窗口先缩短容量；队列在状态行上方，不与项目名覆盖。
- `TerminalHost`持有标题生命周期，`WindowTitle`只在内容变化时更新。标题为项目短名与已有会话名，无名称时回退CodebaseAgent；命名完成、重命名与会话切换重新读取显示元数据。
- `ConversationCatalog::title`只读指定会话的标题元数据并沿用路径校验，绘制不扫描会话历史。未新增自动命名请求或后台轮询。
- Windows保存原控制台标题并在退出时恢复；非Windows使用终端标题栈，依赖宿主支持。标题文本过滤控制字符并限制宽度。未改变Windows Terminal用户配置。

## 验证

`cargo test --offline -- --test-threads=1`：982通过、0失败、17既有忽略；日志`target/header-move-verified.log`。覆盖状态行宽窄布局、Queue与模型位置、标题回退与控制字符过滤、目录标题读取及范围校验。格式和差异检查通过，开发构建及默认安装完成。

首次并行全套测试中，既有`steer_runtime_edges`在建立临时Thread时出现一次`ThreadAlreadyActive`；该fixture用进程ID和系统时间组成目录名，串行完整复跑通过，未改动无关运行逻辑。该原因尚未独立复现确证。

通过现有TestBackend导出并查看普通及窄窗口图像；[普通布局](../assets/2026-10-27-composer-status/ordinary.png)、[窄窗口](../assets/2026-10-27-composer-status/header-short.png)。这些验证实际渲染输出，不等同真实终端标签页验收；终端标题与退出恢复的用户体验待复核。
