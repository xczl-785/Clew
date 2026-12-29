# Desktop UI 地基迁移 · Wave 3

默认隔离预览与真实 Mac Electron 输入路径可运行。工具栏、模型/权限选择、图片、浏览器批注、队列及占用态已迁入统一标准件。继续 Wave 4–6，不合 master、不替换日常应用。

## 清零与变化

删除 composer-toolbar.css、composer-choice-popovers.css、context-meter.css、image-attachments.css、browser-annotation-attachment.css。旧 CSS **19→14**，护栏发生项 **243→216**，数据圆环精确例外仍1，无新增豁免。同步移除 style.css/workspace-polish.css 中已迁移输入区规则。

保留自定义可搜索模型菜单、IME、列表滚动、运行态禁用及草稿所有权；紧凑布局按容器宽度收敛。图片与批注复用 Dialog/Popover，保留原生内容遮挡上报、单关闭入口、回焦、缩放和重附图。未改业务权限、消息载荷和存储。

## 实跑与反例

Apple Silicon Mac，真实 Chrome/Electron DOM，隔离 HOME/userData、合成图像/项目、当前 Rust 的明确标记 loopback QA sidecar；不读取日常数据、不调用真实模型供应商。

- typecheck、preview:typecheck、build、preview:build、check:ui-boundaries 全过。
- shell212/212、renderer单元62/62、preview11/11；continuity、command-activity、候选搜索、上下文仪表通过。
- composer-controls13组通过，含4种紧凑布局至少4完整选项、模型/思考运行态禁用、搜索及IME、滚动与回焦、旧目录冲突刷新和草稿归属。
- 图片/批注无旧CSS浏览器夹具8组通过：唯一关闭、缩放/箭头/Tab/Esc、遮挡上报、内按外放不关闭、重附图失败/迟到成功、丢失图片、批注编辑删除与分离、390px深色无溢出。
- 真实Mac Electron图片链路15组通过：4K图片预处理、双图上传、冷重开与缺图、IME事件、压缩不重传图片、真实Guest两帧PNG及像素/视口比例。发送后编辑的保留/移除/新增/纯图片/缺图及独立草稿实际通过。
- Windows chrome实际DOM布局、三栏/拖动右栏、390px抽屉回归通过（不是Windows原生）。

旧E2E夹具已对齐当前模型选择、压缩提示和设置类别契约；后台标题请求与主会话请求分开计数。原生浏览器截图测试不再等待会话结束才移除的指针层，而直接走生产截图遮罩路径；不改生产实现、不放宽像素及结构断言。

视觉自检：390px深色图片弹层与批注无横向溢出；输入菜单完整行、焦点与空间收敛正常。真实系统输入法/原生剪贴板、Windows原生、真实供应商及主人体验仍未验。最终统一两遍独审尚未进行。

证据：本机工程收尾记录 `2026-12-29-Clew-UI-Foundation/Wave3`，含日志、截图、原生结果及SHA256清单。
