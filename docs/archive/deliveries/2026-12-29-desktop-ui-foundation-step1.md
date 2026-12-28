# Desktop UI 地基重做 · Step 1

## 结果与范围

默认隔离预览的既有工作台可运行；新增 `#ui-kit` 19 组标准件可使用。仅在 `refactor/desktop-ui-foundation` 交付，基于 master `cc5adae7`，不合入 master，不替换本机安装。本波不迁移业务页面；下一 Wave 等共享指令板派发。

- **旧 CSS 删除：0**。29 个旧 CSS 字节未改，按路线图留待后续逐波整文件删除。
- **迁移白名单：29 CSS、266 旧违规发生项**；本波建立初始基线，未增加后续豁免。ContextMeter 的真正数据圆环另有1条精确、附理由记录，不是整文件免检。
- 原生辅助窗口3个与第三方 xterm CSS 保持原样。

## 实际变化

- 新增语义 Token、Tailwind v4 编译接线及统一 `ui/` 出口；19组控件覆盖键盘、焦点、禁用、错误态和浅深主题。控件支持调用方样式、ref和原有ARIA属性。
- build与preview共用同一PostCSS/esbuild插件；依赖锁定版本，正式许可证采集明确覆盖编译后的Tailwind CSS。独立检查新增15个直接依赖的LICENSE均存在。当前只在验收页使用的Radix等代码不进入生产bundle，后续实际进入bundle时仍由现有metafile许可证机制自动采集。
- 采用Tailwind官方theme/utilities拆分导入，等价于完整导入但**不启用全局Preflight**；否则会重置未迁移业务页面。工具类important对抗迁移期无layer的旧规则，而非新建业务覆盖CSS。旧CSS退场后可去掉此迁移优先级措施。
- **生产CSP未修改**。严格按源HTML的CSP验证Radix定位可工作，无需放宽style-src-attr，更未改script-src或connect-src。严格测试不加载无关preview host，避免其fixture图片预取造成假阳性。
- 生产编译常量关闭验收入口，连同验收组件代码被消除。preview有入口，普通工作台无新增菜单。
- 护栏以逐处签名+数量识别旧债，新增控件、内联SVG、硬编码色值、数字层级、新业务CSS立即失败；删除后stale基线也失败。`--prune-baseline`只删不增。

## 验证

Apple Silicon macOS，Chrome真实DOM、隔离预览fixture；无真实账户/模型/业务数据。

| 检查 | 结果 |
| --- | --- |
| `npm run typecheck` / `npm run preview:typecheck` | 退出0 |
| `npm run build` / `npm run preview:build` | 退出0，许可证生成 |
| `npm run check:ui-boundaries` | 退出0，29/266/1 |
| `npm run test:shell` | 212/212（含护栏15与地基3） |
| `node --test test/renderer/*.test.mjs` | 62/62 |
| `npm run preview:check` | 11项通过，使用本机Chrome可执行文件，无业务特殊参数 |
| `npm run test:ui-kit` | 13组通过；浅深主题、浮层、方向键/Esc/焦点返回、Dialog/Popover内Select；console/CSP违规0 |
| 默认工作台视觉对照 | 两种主题、1440×1000截图与cc5adae7旧CSS产物逐字节一致 |
| 独立计算样式对照 | 232 DOM元素布局、字体、颜色、边框等值一致 |
| 生产验收入口排除 | 构建测试证明JS不含验收组件，正式/预览编译CSS完全相同 |

关键反例：新文件裸select、旧文件追加同一select、foo.css、SVG/颜色、Tailwind `z-50 / z-[9999]`均拦截，探针恢复后护栏通过。原有数据圆环只允许精确匹配。

## 独立审查与修复

新上下文审查发现并复验了3项实质问题：

1. Popover内部Select portal在较低层，被父背景盖住。改为小型父浮层语义context，让子portal同层后绘制；截图和选择交互都验证，不把可点击当作可见。
2. 数字Tailwind z工具类可绕过护栏。已补正负数字、variants、arbitrary与important负例，语义层级不误拦。
3. Input类型可产生checkbox/radio。改为显式受支持输入类型union，不增加运行期保护壳。

独立审查最终通过。完整报告、测试日志、浅深/嵌套截图、原始指令与SHA256清单保存在本机所属工程交付归档（`2026-12-29-Clew-UI-Foundation/Step1`）。

## 未验项

未运行原生Electron/Rust sidecar、Windows、真实模型或用户会话；未逐页重验全部旧业务界面，未进行LC主观视觉验收。Chrome隔离预览和源码/构建验证不替代以上项目。技术完成并推送后等待外部两遍审计，不提前开工Wave1。
