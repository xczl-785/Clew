# Desktop：项目展开与切换分离

每个项目行是独立的展开按钮（图标、名称和空白），右侧「…」菜单独立；Enter/Space 开合，读屏可读展开状态。可同时展开多个项目，浏览其活动会话。该阶段还允许从项目菜单打开内联归档，现已改为[设置管理归档](desktop-settings-archives.md)，项目展开只读取活动项。展开或折叠只改变本窗口的侧栏：不会切换当前项目，不会更换正在看的会话或草稿，不会停掉流式输出或已等待的审批，窄窗也不会因此收起侧栏。可直接点击会话进入，或用项目菜单「打开项目」返回该项目最近查看的会话（没有则打开项目的新对话）。项目被从桌面移除时清理相应展开状态；不把展开状态存为新项目数据。

## 读取边界

展开时沿用该项目现有分页缓存和标题查询，同一页查询单飞；折叠不请求标题、不释放会话写者。全局发现和当前项目自动更新保留：外部 TUI 新写入并触发刷新时，不重新折叠用户打开的其他组。**非当前组不是实时监视器**；重新展开、显式切换到该组或从项目菜单刷新时，再按需读取标题页。不新增多个项目的后台轮询，也不因展开读任何会话正文或申请写者。

## 复验

- 生产 renderer：`cd desktop && npm run typecheck && npm run build`。
- 使用实际 Chrome 加载该 renderer 的隔离合成桥：`CHROME_BIN="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" node src/renderer/browser-check.mjs`。验证两个项目同时展开、Space 操作整行展开按钮、折叠当前项目时草稿和标题不变、外部发现不折已有两组、再展开旁组读到新标题、查看旁组归档不切走、既有流/审批不中断，及 640×570 点击项目行不关侧栏。浏览器夹具不替代原生应用、真实 TUI 及各平台体验验收。

## 独立 macOS 验证

较早的独立实包 `f9b8016`（asar `96897e15b4b3b031a988d962504ce73f81cf45bb5dab3854c855e6a3f32756d4`）用两个真实合成 Git 根和单独发起的普通 CBA 进程，**3/3**。箭头键盘用 Space，两个项目能同时展；折当前组不切会话；切 A/B 两条未发草稿保持。独立 CLI 刚写当前根的会话 2318ms 后自动出现，两组与选择、草稿不变。非当前项目停止常驻刷新，核验的是重新展开时取到在此期间保存的新历史。没有个人目录或账号，不是 Windows 验收。[双组真窗](desktop-project-disclosure-images/01-two-projects-open-with-current-history.png)。

当前整行回归：`test/e2e/desktop-project-switch-check.mjs` 在 Mac 宽窗与窄窗实测图标、名称、空白、键盘和独立菜单。旧基线点击项目名误导航，修后只开合；空项目仍能从菜单进入，已读空列表刷新不闪变为加载提示。原生会话、草稿与刷新回归用 `test/e2e/desktop-project-rows-check.mjs`，在 Mac 图形会话指定 `CBA_QA_TMPDIR`、`--cli`（独立同版 CLI）、`--fixtures "$PWD/test/e2e"`，可选 `--packaged` 和 `--artifacts`。这些不替代 Windows 验收。
