import * as React from "react";
import {
  ArrowRight,
  FolderOpen,
  Moon,
  Plus,
  Settings2,
  Sun,
  Trash2,
} from "lucide-react";
import {
  Badge,
  Banner,
  Button,
  Card,
  Checkbox,
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
  Disclosure,
  DisclosureContent,
  DisclosureTrigger,
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  EmptyState,
  IconButton,
  Input,
  ListGroup,
  ListGroupItem,
  Popover,
  PopoverClose,
  PopoverContent,
  PopoverTrigger,
  SegmentedControl,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Tag,
  Textarea,
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "./index";

function Example({
  name,
  children,
  className = "",
}: {
  name: string;
  children: React.ReactNode;
  className?: string;
}) {
  const id = React.useId();
  return (
    <section
      data-ui-group={name}
      aria-labelledby={id}
      className={`min-w-0 space-y-4 rounded-panel border border-solid border-subtle bg-canvas p-5 ${className}`}
    >
      <h2 id={id} className="m-0 text-sm font-semibold text-primary">
        {name}
      </h2>
      {children}
    </section>
  );
}
const row = "flex flex-wrap items-center gap-3";
const fieldLabel = "flex flex-col gap-2 text-sm font-medium text-primary";
const checkLabel = "flex items-center gap-2 text-sm font-normal text-primary";

/** Development fixture only. Does not use app IPC, saved preferences or user data. */
export function UiKitPreview() {
  const [initialTheme] = React.useState(() =>
    document.documentElement.getAttribute("data-theme"),
  );
  const [theme, setTheme] = React.useState<"light" | "dark">(() =>
    initialTheme === "dark" ? "dark" : "light",
  );
  const [segment, setSegment] = React.useState("recent");
  const [selection, setSelection] = React.useState("local");
  const [notifications, setNotifications] = React.useState(true);
  const [tagVisible, setTagVisible] = React.useState(true);
  const [dialogName, setDialogName] = React.useState("新工作区");
  const [message, setMessage] = React.useState(
    "可用 Tab 浏览控件；悬停或聚焦查看提示。",
  );
  React.useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
  }, [theme]);
  React.useEffect(
    () => () => {
      if (initialTheme === null)
        document.documentElement.removeAttribute("data-theme");
      else document.documentElement.setAttribute("data-theme", initialTheme);
    },
    [initialTheme],
  );

  return (
    <TooltipProvider delayDuration={180}>
      <main
        data-ui="kit"
        className="h-full overflow-auto font-sans bg-surface p-4 text-sm leading-normal text-primary sm:p-8"
      >
        <div className="mx-auto max-w-6xl space-y-6">
          <header className="flex flex-wrap items-start justify-between gap-4">
            <div className="space-y-2">
              <p className="m-0 text-xs font-medium tracking-widest text-muted">
                CLEW · UI FOUNDATION
              </p>
              <h1 className="m-0 text-2xl font-semibold text-primary">
                标准件验收
              </h1>
              <p className="m-0 text-sm text-muted">
                19 组原语 · 正常、禁用与错误态 · 键盘与浮层
              </p>
            </div>
            <div className={row}>
              <Button
                onClick={() => {
                  location.hash = "";
                  location.reload();
                }}
              >
                返回工作台
              </Button>
              <Button
                aria-label="切换主题"
                aria-pressed={theme === "dark"}
                onClick={() => setTheme(theme === "light" ? "dark" : "light")}
              >
                {theme === "light" ? (
                  <Moon aria-hidden="true" size={16} />
                ) : (
                  <Sun aria-hidden="true" size={16} />
                )}
                {theme === "light" ? "深色" : "浅色"}
              </Button>
            </div>
          </header>
          <p className="m-0 text-sm text-muted">
            Tab 聚焦；方向键切换选项；Space / Enter 操作；Esc
            关闭浮层并返回触发器。悬停与焦点使用真实交互状态。
          </p>
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
            <Example name="01 · Button">
              <div className={row}>
                <Button
                  variant="primary"
                  onClick={() => setMessage("已执行按钮示例。")}
                >
                  新建会话
                  <Plus aria-hidden="true" size={14} />
                </Button>
                <Button>次要操作</Button>
                <Button variant="ghost">轻量操作</Button>
                <Button
                  variant="danger"
                  onClick={() => setMessage("错误态示例：未执行任何真实删除。")}
                >
                  危险操作
                </Button>
                <Button disabled>不可用</Button>
              </div>
              <div className={row}>
                <Button size="sm">小</Button>
                <Button size="md">中</Button>
                <Button size="lg">大</Button>
              </div>
            </Example>
            <Example name="02 · IconButton">
              <div className={row}>
                <IconButton
                  aria-label="新建示例"
                  onClick={() => setMessage("已点击新建图标。")}
                >
                  <Plus aria-hidden="true" size={18} />
                </IconButton>
                <IconButton aria-label="设置示例">
                  <Settings2 aria-hidden="true" size={18} />
                </IconButton>
                <IconButton aria-label="删除示例" variant="danger">
                  <Trash2 aria-hidden="true" size={16} />
                </IconButton>
                <IconButton aria-label="不可用的图标" disabled>
                  <ArrowRight aria-hidden="true" size={18} />
                </IconButton>
              </div>
            </Example>
            <Example name="03 · Input">
              <label className={fieldLabel} htmlFor="kit-input">
                工作区名称
                <Input id="kit-input" placeholder="输入名称" />
              </label>
              <Input aria-label="只读示例" readOnly value="只读内容" />
              <Input aria-label="禁用输入" disabled placeholder="不可用" />
              <label className={fieldLabel} htmlFor="kit-invalid">
                名称校验
                <Input
                  id="kit-invalid"
                  aria-invalid="true"
                  aria-describedby="kit-input-error"
                  defaultValue=""
                  placeholder="必填"
                />
              </label>
              <p id="kit-input-error" className="m-0 text-xs text-danger">
                请输入工作区名称。
              </p>
            </Example>
            <Example name="04 · Textarea">
              <label className={fieldLabel} htmlFor="kit-textarea">
                任务描述
                <Textarea id="kit-textarea" placeholder="想完成什么？" />
              </label>
              <Textarea aria-label="禁用文本域" disabled value="不可编辑" />
              <Textarea
                aria-label="有错误的文本域"
                aria-invalid="true"
                aria-describedby="kit-textarea-error"
                placeholder="尚未填写"
              />
              <p id="kit-textarea-error" className="m-0 text-xs text-danger">
                任务描述不能为空。
              </p>
            </Example>
            <Example name="05 · Select">
              <label className={fieldLabel} htmlFor="kit-select">
                执行环境
              </label>
              <Select value={selection} onValueChange={setSelection}>
                <SelectTrigger id="kit-select" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="local">本机环境</SelectItem>
                  <SelectItem value="isolated">隔离环境</SelectItem>
                  <SelectItem value="offline" disabled>
                    离线环境（不可用）
                  </SelectItem>
                </SelectContent>
              </Select>
              <Select disabled defaultValue="local">
                <SelectTrigger aria-label="禁用选择" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="local">不可用</SelectItem>
                </SelectContent>
              </Select>
              <Select>
                <SelectTrigger
                  aria-label="必选环境"
                  aria-invalid="true"
                  aria-describedby="kit-select-error"
                  className="w-full"
                >
                  <SelectValue placeholder="请选择环境" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="local">本机环境</SelectItem>
                </SelectContent>
              </Select>
              <p id="kit-select-error" className="m-0 text-xs text-danger">
                请选择执行环境。
              </p>
            </Example>
            <Example name="06 · Switch">
              <label className={checkLabel} htmlFor="kit-switch">
                <Switch id="kit-switch" defaultChecked />
                完成时通知
              </label>
              <label className={checkLabel} htmlFor="kit-switch-off">
                <Switch id="kit-switch-off" />
                声音提示
              </label>
              <label className={checkLabel} htmlFor="kit-switch-disabled">
                <Switch id="kit-switch-disabled" disabled defaultChecked />
                禁用（开启）
              </label>
              <label className={checkLabel} htmlFor="kit-switch-error">
                <Switch
                  id="kit-switch-error"
                  aria-invalid="true"
                  aria-describedby="kit-switch-error-text"
                />
                需要开启的选项
              </label>
              <p id="kit-switch-error-text" className="m-0 text-xs text-danger">
                示例错误：此选项尚未开启。
              </p>
            </Example>
            <Example name="07 · Checkbox">
              <label className={checkLabel} htmlFor="kit-checkbox">
                <Checkbox id="kit-checkbox" defaultChecked />
                包含当前文件
              </label>
              <label className={checkLabel} htmlFor="kit-mixed">
                <Checkbox id="kit-mixed" defaultChecked="indeterminate" />
                部分选中
              </label>
              <label className={checkLabel} htmlFor="kit-checkbox-disabled">
                <Checkbox id="kit-checkbox-disabled" disabled defaultChecked />
                禁用（选中）
              </label>
              <label className={checkLabel} htmlFor="kit-checkbox-error">
                <Checkbox
                  id="kit-checkbox-error"
                  aria-invalid="true"
                  aria-describedby="kit-checkbox-error-text"
                />
                确认选择
              </label>
              <p
                id="kit-checkbox-error-text"
                className="m-0 text-xs text-danger"
              >
                请至少选择一项。
              </p>
            </Example>
            <Example name="08 · Tabs">
              <Tabs defaultValue="overview">
                <TabsList aria-label="预览视图">
                  <TabsTrigger value="overview">概览</TabsTrigger>
                  <TabsTrigger value="files">文件</TabsTrigger>
                  <TabsTrigger value="history" disabled>
                    历史
                  </TabsTrigger>
                </TabsList>
                <TabsContent value="overview">当前工作区概览。</TabsContent>
                <TabsContent value="files">此工作区尚无文件。</TabsContent>
                <TabsContent value="history">历史内容。</TabsContent>
              </Tabs>
            </Example>
            <Example name="09 · SegmentedControl">
              <SegmentedControl
                aria-label="排序方式"
                options={[
                  { value: "recent", label: "最近" },
                  { value: "name", label: "名称" },
                  { value: "size", label: "大小", disabled: true },
                ]}
                value={segment}
                onValueChange={setSegment}
              />
              <SegmentedControl
                aria-label="禁用的排序方式"
                disabled
                options={[
                  { value: "recent", label: "最近" },
                  { value: "name", label: "名称" },
                ]}
                value="recent"
                onValueChange={() => {}}
              />
              <p className="m-0 text-xs text-muted">
                当前选择：{segment === "recent" ? "最近" : "名称"}
              </p>
            </Example>
            <Example name="10 · Dialog">
              <Dialog>
                <DialogTrigger asChild>
                  <Button>打开对话框</Button>
                </DialogTrigger>
                <DialogContent>
                  <DialogTitle>新建工作区</DialogTitle>
                  <DialogDescription>
                    这是交互示例，不会创建真实文件。
                  </DialogDescription>
                  <label className={fieldLabel} htmlFor="kit-dialog-name">
                    工作区名称
                    <Input
                      id="kit-dialog-name"
                      value={dialogName}
                      onChange={(event) => setDialogName(event.target.value)}
                    />
                  </label>
                  <div className="mt-4 space-y-2">
                    <label className={fieldLabel} htmlFor="kit-dialog-select">
                      对话框内选择
                    </label>
                    <Select defaultValue="local">
                      <SelectTrigger id="kit-dialog-select" className="w-full">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="local">本机环境</SelectItem>
                        <SelectItem value="isolated">隔离环境</SelectItem>
                      </SelectContent>
                    </Select>
                  </div>
                  <div className="mt-6 flex justify-end gap-2">
                    <DialogClose asChild>
                      <Button>取消</Button>
                    </DialogClose>
                    <DialogClose asChild>
                      <Button
                        variant="primary"
                        disabled={!dialogName.trim()}
                        onClick={() =>
                          setMessage(`对话框已确认：${dialogName}`)
                        }
                      >
                        完成
                      </Button>
                    </DialogClose>
                  </div>
                </DialogContent>
              </Dialog>
              <Dialog>
                <DialogTrigger asChild>
                  <Button disabled>不可用的对话框</Button>
                </DialogTrigger>
              </Dialog>
            </Example>
            <Example name="11 · Popover">
              <Popover>
                <PopoverTrigger asChild>
                  <Button>打开浮层</Button>
                </PopoverTrigger>
                <PopoverContent aria-label="显示设置">
                  <p className="m-0 mb-3 font-medium">显示设置</p>
                  <label className={checkLabel} htmlFor="kit-popover-switch">
                    <Switch id="kit-popover-switch" defaultChecked />
                    显示行号
                  </label>
                  <label className={fieldLabel} htmlFor="kit-popover-select">
                    浮层内选择
                  </label>
                  <Select defaultValue="local">
                    <SelectTrigger
                      id="kit-popover-select"
                      className="mt-2 w-full"
                    >
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value="local">本机环境</SelectItem>
                      <SelectItem value="isolated">隔离环境</SelectItem>
                    </SelectContent>
                  </Select>
                  <PopoverClose asChild>
                    <Button className="mt-4">完成</Button>
                  </PopoverClose>
                </PopoverContent>
              </Popover>
              <Popover>
                <PopoverTrigger asChild>
                  <Button disabled>不可用的浮层</Button>
                </PopoverTrigger>
              </Popover>
            </Example>
            <Example name="12 · DropdownMenu">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button>
                    更多操作
                    <ChevronIcon />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuLabel>会话操作</DropdownMenuLabel>
                  <DropdownMenuItem
                    onSelect={() =>
                      setMessage("已选择菜单：复制链接（演示）。")
                    }
                  >
                    复制链接
                  </DropdownMenuItem>
                  <DropdownMenuItem disabled>导出（不可用）</DropdownMenuItem>
                  <DropdownMenuCheckboxItem
                    checked={notifications}
                    onCheckedChange={setNotifications}
                  >
                    完成时通知
                  </DropdownMenuCheckboxItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    destructive
                    onSelect={() =>
                      setMessage("已选择菜单：删除（演示，未删除真实数据）。")
                    }
                  >
                    <Trash2 aria-hidden="true" size={14} />
                    删除
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button disabled>不可用的菜单</Button>
                </DropdownMenuTrigger>
              </DropdownMenu>
            </Example>
            <Example name="13 · Tooltip">
              <div className={row}>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <IconButton aria-label="提示示例">
                      <Settings2 aria-hidden="true" size={18} />
                    </IconButton>
                  </TooltipTrigger>
                  <TooltipContent>调整工作区显示</TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button>聚焦或悬停</Button>
                  </TooltipTrigger>
                  <TooltipContent>Tab 聚焦也会显示此提示</TooltipContent>
                </Tooltip>
              </div>
            </Example>
            <Example name="14 · Disclosure">
              <Disclosure>
                <DisclosureTrigger>查看附加信息</DisclosureTrigger>
                <DisclosureContent>
                  展开内容保留在当前阅读上下文，不弹出新窗口。
                  <Button
                    size="sm"
                    className="mt-2"
                    onClick={() => setMessage("已操作展开内容中的按钮。")}
                  >
                    内容中的操作
                  </Button>
                </DisclosureContent>
              </Disclosure>
              <Disclosure disabled>
                <DisclosureTrigger>禁用的折叠项</DisclosureTrigger>
                <DisclosureContent>不可展开内容。</DisclosureContent>
              </Disclosure>
            </Example>
            <Example name="15 · Badge">
              <div className={row}>
                <Badge>草稿</Badge>
                <Badge intent="positive">已完成</Badge>
                <Badge intent="warn">待确认</Badge>
                <Badge intent="danger">失败</Badge>
              </div>
            </Example>
            <Example name="16 · Tag">
              <div className={row}>
                <Tag>只读标签</Tag>
                {tagVisible ? (
                  <Tag
                    onRemove={() => setTagVisible(false)}
                    removeLabel="移除 TypeScript 标签"
                  >
                    TypeScript
                  </Tag>
                ) : (
                  <Button size="sm" onClick={() => setTagVisible(true)}>
                    恢复标签
                  </Button>
                )}
                <Tag disabled onRemove={() => {}} removeLabel="不可移除的标签">
                  已锁定
                </Tag>
                <Tag intent="danger">无效标签</Tag>
              </div>
            </Example>
            <Example name="17 · Card / ListGroup">
              <Card>
                <p className="m-0 font-medium">工作区卡片</p>
                <p className="m-0 mt-1 text-xs text-muted">
                  内容与容器分离，保持自然阅读顺序。
                </p>
              </Card>
              <ListGroup aria-label="示例文件">
                <ListGroupItem>
                  <span>README.md</span>
                  <Badge>文档</Badge>
                </ListGroupItem>
                <ListGroupItem>
                  <span>src/</span>
                  <Badge>目录</Badge>
                </ListGroupItem>
              </ListGroup>
            </Example>
            <Example name="18 · EmptyState">
              <EmptyState
                icon={<FolderOpen size={26} />}
                title="还没有工作区"
                description="添加一个目录即可开始。"
                action={
                  <Button
                    onClick={() =>
                      setMessage("空状态操作已触发；示例不会访问文件系统。")
                    }
                  >
                    添加目录
                  </Button>
                }
              />
            </Example>
            <Example name="19 · Banner">
              <Banner>只有示例数据，不会更改工作台。</Banner>
              <Banner intent="positive">已保存。</Banner>
              <Banner intent="warn">有尚未保存的内容。</Banner>
              <Banner intent="danger">保存失败，请重试。</Banner>
            </Example>
          </div>
          <div
            role="status"
            aria-live="polite"
            data-testid="ui-kit-feedback"
            className="rounded-control border border-solid border-subtle bg-canvas px-4 py-3 text-sm text-muted"
          >
            {message}
          </div>
        </div>
      </main>
    </TooltipProvider>
  );
}
function ChevronIcon() {
  return <ArrowRight aria-hidden="true" size={14} />;
}

export default UiKitPreview;
