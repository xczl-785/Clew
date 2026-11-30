import {
  type FormEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type {
  McpDestination,
  McpEdit,
  McpProbeReport,
  McpSettings,
} from "../shared";
import { Icon } from "./parts";
import "./mcp-settings.css";

type Server = McpSettings["servers"][number];
type Transport = McpDestination["transport"];
type Editor = { kind: "add" } | { kind: "details" | "replace"; id: string };
type Check = { id: string; version: string; report: McpProbeReport };
type Pending = "read" | "write" | "check";

const toolLimit = 32;
const serverLimit = 8;
const transportName = (t: Transport) =>
  t === "stdio" ? "STDIO" : "Streamable HTTP";
const errorHas = (error: unknown, code: string) =>
  error instanceof Error && error.message.split(/[^a-z_]+/).includes(code);

function operationError(error: unknown, operation: Pending) {
  if (errorHas(error, "mcp_server_exists")) return "该服务名称已登记。";
  if (errorHas(error, "invalid_mcp_edit"))
    return "配置格式无效。请核对名称、传输参数或工具选择后再试。";
  if (errorHas(error, "mcp_tools_required")) return "请先检查连接并选择工具。";
  if (errorHas(error, "invalid_configuration"))
    return "本机共享配置无效，无法在这里覆盖。请核对配置文件。";
  if (errorHas(error, "protected_path"))
    return "该配置路径受保护，未写入任何更改。";
  if (errorHas(error, "mcp_policy_unavailable"))
    return "无法读取工作区的有效权限，本次没有连接。";
  if (errorHas(error, "mcp_project_required"))
    return "请从工作台打开项目文件夹，再检查此服务。";
  if (errorHas(error, "mcp_probe_timeout"))
    return "检查未在限时内完成。不会将此服务标为可用。";
  if (errorHas(error, "mcp_server_not_found"))
    return "该服务已不存在，请重新打开 MCP 服务设置。";
  if (
    errorHas(error, "busy") ||
    errorHas(error, "mcp_check_in_progress") ||
    errorHas(error, "mcp_confirmation_in_progress")
  )
    return "配置或检查正被使用，请稍后重试。";
  if (operation === "read") return "无法读取本机 MCP 配置。";
  return operation === "check"
    ? "未能完成检查，请重试。"
    : "未能保存更改，请重试。";
}

function checkLabel(report: McpProbeReport) {
  if (report.cleanup === "unconfirmed") return "未能确认连接或进程已清理";
  switch (report.status) {
    case "available":
      return "上次检查通过";
    case "unavailable":
      return "上次检查未通过";
    case "policyDenied":
      return "当前权限不允许检查";
    case "unsupportedPlatform":
      return "当前平台不支持检查";
    case "cancelled":
      return "上次检查已取消";
  }
}

function checkDescription(report: McpProbeReport) {
  if (report.cleanup === "unconfirmed")
    return "本次没有确认连接或进程已关闭，不会将服务标为可用。";
  if (report.status === "policyDenied")
    return "检查未获得当前工作区的权限。没有提高权限或绕过限制。";
  if (report.status === "unsupportedPlatform")
    return "此平台不支持运行该传输。";
  if (report.status === "unavailable")
    return "未能完成握手或读取工具目录。请核对服务配置后重试。";
  if (report.status === "cancelled") return "检查已取消，没有更改配置。";
  return "已完成握手、读取目录并关闭连接；没有调用工具。";
}

function OptionalValues({
  title,
  values,
  max,
  maxLength,
  emptyAllowed = false,
  onChange,
}: {
  title: string;
  values: string[];
  max: number;
  maxLength: number;
  emptyAllowed?: boolean;
  onChange: (values: string[]) => void;
}) {
  return (
    <div className="cba-mcp-optional-values">
      {values.map((value, index) => (
        <div className="cba-mcp-value-row" key={index}>
          <input
            aria-label={title + " " + (index + 1)}
            type="text"
            value={value}
            required={!emptyAllowed}
            maxLength={maxLength}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) =>
              onChange(
                values.map((old, i) =>
                  i === index ? event.target.value : old,
                ),
              )
            }
          />
          <button
            type="button"
            className="cba-mcp-icon-button"
            aria-label={"移除" + title + " " + (index + 1)}
            onClick={() => onChange(values.filter((_, i) => i !== index))}
          >
            <Icon n="close" size={14} />
          </button>
        </div>
      ))}
      <button
        type="button"
        className="cba-settings-secondary"
        disabled={values.length >= max}
        onClick={() => onChange([...values, ""])}
      >
        添加{title}
      </button>
    </div>
  );
}

function DestinationForm({
  server,
  pending,
  save,
  problem,
}: {
  server?: Server;
  pending: boolean;
  save: (edit: McpEdit) => void;
  problem: string;
}) {
  const heading = useId();
  const [name, setName] = useState("");
  const [transport, setTransport] = useState<Transport>(
    server?.transport ?? "stdio",
  );
  const [url, setUrl] = useState("");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState<string[]>([]);
  const [cwd, setCwd] = useState("");
  const [envVars, setEnvVars] = useState<string[]>([]);
  const [validation, setValidation] = useState("");
  const missingRequired =
    (!server && !name.trim()) ||
    !(transport === "stdio" ? command : url).trim();

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || !event.currentTarget.reportValidity()) return;
    setValidation("");
    let destination: McpDestination;
    if (transport === "streamable_http") {
      const raw = url.trim();
      // Explain common input mistakes without becoming the policy authority.
      // The host validates the raw URL, including canonical loopback forms.
      let address: URL;
      try {
        address = new URL(raw);
      } catch {
        setValidation("请输入完整的 URL。");
        return;
      }
      if (
        !/^https?:\/\//.test(raw) ||
        /[\\\s]/.test(raw) ||
        address.username ||
        address.password ||
        /[?#]/.test(raw)
      ) {
        setValidation("请填写直连 URL，不含用户名、密码、查询参数或片段。");
        return;
      }
      destination = { transport, url: raw };
    } else {
      if (envVars.some((item) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(item))) {
        setValidation("环境变量请逐项填写名称，不填等号或值。");
        return;
      }
      destination = {
        transport,
        command,
        args,
        ...(cwd ? { cwd } : {}),
        ...(envVars.length ? { envVars } : {}),
      };
    }
    save(
      server
        ? { action: "update", id: server.id, destination }
        : { action: "add", id: name, destination },
    );
  }

  return (
    <form
      className="cba-mcp-editor"
      onSubmit={submit}
      aria-labelledby={heading}
    >
      <span id={heading} className="cba-settings-sr">
        {server ? "替换服务连接配置" : "添加 MCP 服务"}
      </span>
      <fieldset className="cba-mcp-fields" disabled={pending}>
        {server ? (
          <p className="cba-mcp-note" data-mcp-focus tabIndex={-1}>
            请完整填写新的连接配置。更改地址或启动参数会停用服务，并清除原工具选择。
          </p>
        ) : (
          <label className="cba-mcp-field cba-mcp-field-card">
            <span>服务名称</span>
            <input
              data-mcp-focus
              data-testid="mcp-server-name"
              value={name}
              required
              maxLength={32}
              pattern="[A-Za-z0-9][A-Za-z0-9_.\-]*"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setName(event.target.value)}
            />
            <small>最多 32 个字符；以字母或数字开头，可含 . _ -</small>
          </label>
        )}
        <fieldset className="cba-mcp-transport">
          <legend className="cba-settings-sr">类型</legend>
          <div>
            {(["stdio", "streamable_http"] as const).map((kind) => (
              <label key={kind}>
                <input
                  type="radio"
                  name="mcp-transport"
                  checked={transport === kind}
                  data-testid={
                    kind === "stdio" ? "mcp-type-stdio" : "mcp-type-http"
                  }
                  onChange={() => {
                    setTransport(kind);
                    setValidation("");
                  }}
                />
                <span>{transportName(kind)}</span>
              </label>
            ))}
          </div>
        </fieldset>
        {transport === "streamable_http" ? (
          <label className="cba-mcp-field cba-mcp-field-card">
            <span>URL</span>
            <input
              type="url"
              data-testid="mcp-http-url"
              aria-describedby={heading + "-url"}
              value={url}
              required
              maxLength={2048}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setUrl(event.target.value)}
            />
            <small id={heading + "-url"}>
              使用 HTTPS；仅本机环回地址可用 HTTP。不填认证信息。
            </small>
          </label>
        ) : (
          <div className="cba-mcp-field-card cba-mcp-stdio-body">
            <label className="cba-mcp-field">
              <span>启动命令</span>
              <input
                data-testid="mcp-stdio-command"
                value={command}
                required
                maxLength={4096}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setCommand(event.target.value)}
              />
              <small>受信任的本机可执行文件绝对路径。不经过 Shell。</small>
            </label>
            <div className="cba-mcp-field">
              <span>参数（可选）</span>
              <OptionalValues
                title="参数"
                values={args}
                max={64}
                maxLength={4096}
                emptyAllowed
                onChange={setArgs}
              />
              <small>每项按原样传给程序，不按空格拆分。</small>
            </div>
            <div className="cba-mcp-field">
              <span>环境变量传递（可选）</span>
              <OptionalValues
                title="环境变量名称"
                values={envVars}
                max={32}
                maxLength={128}
                onChange={setEnvVars}
              />
              <small>
                只填写要传递的名称，不存值；请勿把凭据写进命令参数。
              </small>
            </div>
            <label className="cba-mcp-field">
              <span>工作目录（可选）</span>
              <input
                data-testid="mcp-stdio-cwd"
                value={cwd}
                maxLength={4096}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setCwd(event.target.value)}
              />
              <small>相对工作区的目录；留空使用工作区。</small>
            </label>
          </div>
        )}
      </fieldset>
      {(validation || problem) && (
        <p className="cba-mcp-error" role="alert">
          {validation || problem}
        </p>
      )}
      <div className="cba-mcp-footer">
        <button
          type="submit"
          className="cba-mcp-primary"
          disabled={pending || missingRequired}
          data-testid="mcp-save"
        >
          {pending ? "正在保存…" : "保存"}
        </button>
      </div>
    </form>
  );
}

function ServerDetails({
  server,
  report,
  pending,
  working,
  problem,
  projectId,
  replace,
  check,
  write,
}: {
  server: Server;
  report?: McpProbeReport;
  pending: Pending | undefined;
  working: boolean;
  problem: string;
  projectId?: string;
  replace: () => void;
  check: () => void;
  write: (edit: McpEdit) => void;
}) {
  const [view, setView] = useState<"details" | "remove">("details");
  const [selection, setSelection] = useState(
    () => new Set(server.enabledTools),
  );
  useEffect(() => {
    if (!report) return;
    const eligible = new Set(
      report.status === "available"
        ? report.tools
            .filter((tool) => tool.schemaSupported)
            .map((tool) => tool.name)
        : [],
    );
    const saved = new Set(server.enabledTools);
    setSelection(
      (before) =>
        new Set(
          [...before].filter((name) => saved.has(name) || eligible.has(name)),
        ),
    );
  }, [report, server.enabledTools]);
  const tools = report?.status === "available" ? report.tools : [];
  const discovered = new Map(tools.map((tool) => [tool.name, tool]));
  const choices = [
    ...tools.map((tool) => tool.name),
    ...server.enabledTools.filter((name) => !discovered.has(name)),
  ];
  const changed =
    selection.size !== server.enabledTools.length ||
    server.enabledTools.some((name) => !selection.has(name));

  return (
    <div className="cba-mcp-editor">
      <div className="cba-mcp-field-card cba-mcp-detail-row">
        <div>
          <b>{transportName(server.transport)}</b>
          {server.httpOrigin && (
            <div className="cba-mcp-note">{server.httpOrigin}</div>
          )}
        </div>
        <button
          type="button"
          className="cba-settings-secondary"
          disabled={working || view === "remove"}
          data-testid="mcp-replace"
          onClick={replace}
        >
          {server.transport === "stdio" ? "替换启动配置" : "替换连接地址"}
        </button>
      </div>
      <section
        className="cba-mcp-field-card cba-mcp-detail-work"
        aria-label="检查与工具"
      >
        <div className="cba-mcp-detail-row">
          <div>
            <h3>检查与工具</h3>
            <p className="cba-mcp-note">
              {!projectId
                ? "打开已登记的工作区后，才能检查连接。"
                : pending === "check"
                  ? "正在检查连接…"
                  : report
                    ? checkDescription(report)
                    : "检查只读取目录，不调用工具，也不启用服务。"}
            </p>
          </div>
          <button
            type="button"
            className="cba-settings-secondary"
            disabled={working || !projectId || view === "remove"}
            data-testid="mcp-check"
            onClick={check}
          >
            {pending === "check" ? "检查中…" : "检查连接"}
          </button>
        </div>
        {report && pending !== "check" && (
          <p
            className="cba-mcp-note"
            role="status"
            data-testid="mcp-check-result"
          >
            {checkLabel(report)}
            {report.status === "available" && !tools.length
              ? "，没有发现工具。"
              : "。"}
          </p>
        )}
        {choices.length > 0 && (
          <>
            <fieldset
              className="cba-settings-card cba-settings-group cba-mcp-tools"
              disabled={working || view === "remove"}
            >
              <legend className="cba-settings-sr">允许的工具</legend>
              {choices.map((name) => {
                const tool = discovered.get(name);
                const selected = selection.has(name);
                const unavailable = !tool?.schemaSupported;
                return (
                  <label className="cba-mcp-tool" key={name}>
                    <span>
                      <b>{name}</b>
                      {unavailable && (
                        <small>
                          {tool
                            ? "不支持的工具参数结构"
                            : report?.status === "available"
                              ? "本次未发现"
                              : "已保存，未经本次检查"}
                        </small>
                      )}
                    </span>
                    <input
                      type="checkbox"
                      data-testid={"mcp-tool-" + name}
                      checked={selected}
                      disabled={
                        !selected &&
                        (unavailable || selection.size >= toolLimit)
                      }
                      onChange={() =>
                        setSelection((before) => {
                          const next = new Set(before);
                          if (!next.delete(name)) next.add(name);
                          return next;
                        })
                      }
                    />
                  </label>
                );
              })}
            </fieldset>
            <p className="cba-mcp-note">
              {server.enabled && !selection.size
                ? "请先停用服务，再清空工具选择。"
                : `已选 ${selection.size} / ${toolLimit}。保存后仍沿用会话审批。`}
            </p>
          </>
        )}
      </section>
      {problem && (
        <p className="cba-mcp-error" role="alert">
          {problem}
        </p>
      )}
      {view === "remove" && (
        <p className="cba-mcp-note" role="status">
          移除「{server.id}」的共享登记及工具选择。不删除本机程序或会话。
        </p>
      )}
      <div className="cba-mcp-footer cba-mcp-detail-footer">
        {view === "remove" ? (
          <>
            <button
              type="button"
              className="cba-settings-secondary"
              disabled={working}
              onClick={() => setView("details")}
            >
              取消
            </button>
            <button
              type="button"
              className="cba-settings-secondary cba-mcp-remove"
              data-testid="mcp-confirm-remove"
              disabled={working}
              onClick={() => write({ action: "remove", id: server.id })}
            >
              确认移除
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className="cba-settings-secondary cba-mcp-remove"
              data-testid="mcp-remove"
              disabled={working}
              onClick={() => setView("remove")}
            >
              移除服务
            </button>
            {choices.length > 0 && (
              <button
                type="button"
                className="cba-mcp-primary"
                data-testid="mcp-save-tools"
                disabled={
                  working || !changed || (server.enabled && !selection.size)
                }
                onClick={() =>
                  write({
                    action: "update",
                    id: server.id,
                    enabledTools: [...selection],
                  })
                }
              >
                保存工具
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

export function McpSettingsPane({
  projectId,
  onWriting,
}: {
  projectId?: string;
  onWriting: (writing: boolean) => void;
}) {
  const api = window.cba;
  const [snapshot, setSnapshot] = useState<McpSettings>();
  const [pending, setPending] = useState<Pending | undefined>("read");
  const [problem, setProblem] = useState("");
  const [notice, setNotice] = useState("");
  const [checks, setChecks] = useState<Check[]>([]);
  const [editor, setEditor] = useState<Editor>();
  const busy = useRef(false);
  const alive = useRef(false);
  const pane = useRef<HTMLDivElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<{ id?: string } | undefined>(undefined);
  const editorFocus = useRef<string | null>(null);
  const activityFocus = useRef<HTMLElement | null>(null);

  useLayoutEffect(() => {
    if (pending || !pane.current) return;
    if (editor && editorFocus.current) {
      const selector = editorFocus.current;
      editorFocus.current = null;
      pane.current.querySelector<HTMLElement>(selector)?.focus();
    } else if (!editor && returnFocus.current) {
      const { id } = returnFocus.current;
      returnFocus.current = undefined;
      const source =
        id &&
        pane.current.querySelector<HTMLButtonElement>(
          `[data-testid="mcp-server-${id}"] [data-testid="mcp-details"]`,
        );
      const fallback = add.current?.disabled ? null : add.current;
      (
        source ||
        fallback ||
        pane.current.querySelector<HTMLElement>("h2")
      )?.focus({ preventScroll: true });
    } else if (
      activityFocus.current?.isConnected &&
      (document.activeElement === document.body || !document.activeElement)
    ) {
      activityFocus.current.focus({ preventScroll: true });
    }
    activityFocus.current = null;
  }, [editor, pending]);

  useEffect(() => {
    alive.current = true;
    let current = true;
    // Reading a settings snapshot never connects to a server.
    void (async () => {
      try {
        const value = await api.mcpSettings(projectId);
        if (current) setSnapshot(value);
      } catch (error) {
        if (current) setProblem(operationError(error, "read"));
      } finally {
        if (current) setPending(undefined);
      }
    })();
    return () => {
      current = false;
      alive.current = false;
    };
  }, [api, projectId]);

  function close() {
    if (busy.current) return;
    setProblem("");
    setNotice("");
    if (editor?.kind === "replace") {
      editorFocus.current = '[data-testid="mcp-replace"]';
      setEditor({ kind: "details", id: editor.id });
    } else {
      setEditor(undefined);
    }
  }

  useEffect(() => {
    if (!editor) return;
    const onEscape = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.defaultPrevented
      )
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      close();
    };
    window.addEventListener("keydown", onEscape, true);
    return () => window.removeEventListener("keydown", onEscape, true);
  }, [editor]);

  async function act(operation: Pending, work: () => Promise<void>) {
    if (busy.current) return;
    busy.current = true;
    activityFocus.current =
      document.activeElement instanceof HTMLElement &&
      pane.current?.contains(document.activeElement)
        ? document.activeElement
        : null;
    setPending(operation);
    if (operation !== "read") onWriting(true);
    setProblem("");
    setNotice("");
    try {
      await work();
    } catch (error) {
      if (!alive.current) return;
      if (errorHas(error, "confirmation_cancelled")) return;
      if (errorHas(error, "version_conflict")) {
        // Do not retry any action on a different saved definition.
        setChecks([]);
        setEditor(undefined);
        setSnapshot(undefined);
        try {
          const current = await api.mcpSettings(projectId);
          if (alive.current) {
            setSnapshot(current);
            setNotice("共享配置已更改，已重新读取。请核对后再操作。");
          }
        } catch (readError) {
          if (alive.current) setProblem(operationError(readError, "read"));
        }
      } else {
        setProblem(operationError(error, operation));
      }
    } finally {
      busy.current = false;
      if (operation !== "read") onWriting(false);
      if (alive.current) setPending(undefined);
    }
  }

  function write(edit: McpEdit, onSuccess?: () => void) {
    if (!snapshot) return;
    const version = snapshot.version;
    void act("write", async () => {
      const next = await api.mcpWrite(projectId, version, edit);
      if (!alive.current) return;
      setSnapshot(next);
      // An exact CAS acknowledges this edit only. Keep observations if the
      // corresponding saved destination was not replaced or removed.
      setChecks((before) =>
        before
          .filter(
            (entry) =>
              entry.version === version &&
              (entry.id !== edit.id ||
                edit.action === "setEnabled" ||
                (edit.action === "update" && !edit.destination)),
          )
          .map((entry) => ({ ...entry, version: next.version })),
      );
      if (edit.action === "remove") returnFocus.current = {};
      if (edit.action === "add") returnFocus.current = { id: edit.id };
      onSuccess?.();
    });
  }

  function check(id: string) {
    if (!snapshot || !projectId) return;
    const version = snapshot.version;
    void act("check", async () => {
      const report = await api.mcpCheck(projectId, version, id);
      if (!alive.current) return;
      setChecks((before) => [
        ...before.filter((entry) => entry.id !== id),
        { id, version, report },
      ]);
    });
  }

  const reportFor = (id: string) =>
    checks.find(
      (entry) => entry.id === id && entry.version === snapshot?.version,
    )?.report;
  const detailed =
    editor && editor.kind !== "add"
      ? snapshot?.servers.find((server) => server.id === editor.id)
      : undefined;
  const working = !!pending;
  const open = (value: Editor) => {
    setProblem("");
    setNotice("");
    returnFocus.current = value.kind === "add" ? {} : { id: value.id };
    editorFocus.current = "[data-mcp-focus]";
    setEditor(value);
  };

  return (
    <div className="cba-mcp-pane" ref={pane}>
      {editor && (
        <button
          type="button"
          className="cba-mcp-back"
          data-testid="mcp-back"
          onClick={close}
          disabled={working}
        >
          <Icon n="back" size={15} /> 返回
        </button>
      )}
      <header className="cba-settings-section-head cba-mcp-heading">
        <h2
          tabIndex={-1}
          data-mcp-focus={
            detailed && editor?.kind === "details" ? true : undefined
          }
        >
          {editor?.kind === "add"
            ? "添加 MCP 服务"
            : editor?.kind === "replace"
              ? "替换连接配置"
              : (detailed?.id ?? "MCP 服务")}
        </h2>
        <p>
          {editor?.kind === "add"
            ? "保存时不会连接或启动。添加后可检查服务并选择允许的工具。"
            : editor?.kind === "replace"
              ? "保留同一服务名称，更换传输地址或启动配置。"
              : detailed
                ? "此服务与 CLI、TUI 共用。"
                : "连接外部工具和数据源，与 CLI 和 TUI 共用。"}
        </p>
      </header>
      {!editor && (
        <section
          className="cba-settings-area cba-mcp-list"
          aria-labelledby="cba-mcp-list-heading"
          aria-busy={working || undefined}
        >
          <div className="cba-settings-group-head cba-mcp-list-head">
            <h3 id="cba-mcp-list-heading">已登记的服务</h3>
            <button
              ref={add}
              type="button"
              className="cba-settings-secondary cba-mcp-add"
              data-testid="mcp-add"
              disabled={
                working || !snapshot || snapshot.servers.length >= serverLimit
              }
              onClick={() => open({ kind: "add" })}
            >
              <Icon n="plus" size={14} /> 添加服务
            </button>
          </div>
          <div className="cba-settings-card cba-settings-group">
            {!snapshot && pending === "read" && (
              <p className="cba-mcp-empty" role="status">
                正在读取本机配置…
              </p>
            )}
            {!snapshot && pending !== "read" && (
              <p className="cba-mcp-empty">未能载入服务列表。</p>
            )}
            {snapshot?.servers.length === 0 && (
              <p className="cba-mcp-empty">还没有添加 MCP 服务。</p>
            )}
            {snapshot?.servers.map((server) => {
              const report = reportFor(server.id);
              const status = report ? checkLabel(report) : "本页尚未检查";
              const description = "cba-mcp-status-" + server.id;
              return (
                <div
                  className="cba-mcp-server"
                  data-testid={"mcp-server-" + server.id}
                  key={server.id}
                >
                  <div className="cba-mcp-server-copy">
                    <b>{server.id}</b>
                    <span id={description}>
                      {transportName(server.transport)} ·{" "}
                      {server.enabled ? "已启用" : "已停用"} · {status} ·{" "}
                      {server.enabledTools.length
                        ? `${server.enabledTools.length} 项工具`
                        : "未选择工具"}
                    </span>
                  </div>
                  <div className="cba-mcp-controls">
                    <button
                      type="button"
                      className="cba-mcp-icon-button"
                      aria-label={"配置 " + server.id}
                      title="服务详情"
                      data-testid="mcp-details"
                      disabled={working}
                      onClick={() => open({ kind: "details", id: server.id })}
                    >
                      <Icon n="settings" size={16} />
                    </button>
                    <input
                      className="cba-settings-switch"
                      type="checkbox"
                      role="switch"
                      aria-label={"启用 " + server.id}
                      aria-describedby={description}
                      data-testid={"mcp-enabled-" + server.id}
                      checked={server.enabled}
                      disabled={
                        working ||
                        (!server.enabled && !server.enabledTools.length)
                      }
                      onChange={(event) =>
                        write({
                          action: "setEnabled",
                          id: server.id,
                          enabled: event.target.checked,
                        })
                      }
                    />
                  </div>
                </div>
              );
            })}
          </div>
          {snapshot && (
            <p className="cba-settings-footnote">
              {snapshot.servers.length >= serverLimit &&
                "已达到 8 个服务的上限。"}
              更改在新建或恢复会话时生效，不会重启当前会话。
            </p>
          )}
          {notice && (
            <p className="cba-settings-footnote" role="status">
              {notice}
            </p>
          )}
          {problem && !editor && (
            <div className="cba-settings-error" role="alert">
              <p>{problem}</p>
              {!snapshot && (
                <button
                  type="button"
                  className="cba-settings-secondary"
                  disabled={working}
                  onClick={() =>
                    void act("read", async () => {
                      const value = await api.mcpSettings(projectId);
                      if (alive.current) setSnapshot(value);
                    })
                  }
                >
                  重新读取
                </button>
              )}
            </div>
          )}
        </section>
      )}
      {editor?.kind === "add" && (
        <div data-testid="mcp-editor">
          <DestinationForm
            pending={working}
            problem={problem}
            save={(edit) => write(edit, () => setEditor(undefined))}
          />
        </div>
      )}
      {editor?.kind === "replace" && detailed && (
        <div data-testid="mcp-editor">
          <DestinationForm
            server={detailed}
            pending={working}
            problem={problem}
            save={(edit) =>
              write(edit, () => {
                editorFocus.current = "[data-mcp-focus]";
                setEditor({ kind: "details", id: detailed.id });
              })
            }
          />
        </div>
      )}
      {editor?.kind === "details" && detailed && (
        <div data-testid="mcp-editor">
          <ServerDetails
            key={detailed.id}
            server={detailed}
            report={reportFor(detailed.id)}
            pending={pending}
            working={working}
            problem={problem}
            projectId={projectId}
            replace={() => open({ kind: "replace", id: detailed.id })}
            check={() => check(detailed.id)}
            write={(edit) => write(edit, () => setEditor(undefined))}
          />
        </div>
      )}
    </div>
  );
}
