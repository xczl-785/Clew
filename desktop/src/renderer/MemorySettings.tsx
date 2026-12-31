import { useEffect, useRef, useState } from "react";
import { useI18n } from "./i18n";
import { settingsText as st } from "./settings-locales";
import {
  Brain,
  Search,
  Save,
  Trash2,
  ArrowUpRight,
  RefreshCw,
} from "lucide-react";
import type { MemoryRequest, MemoryResult, Project } from "../shared";
import { Button, Card, Input, Textarea } from "./ui";

export function MemorySettings({ project }: { project?: Project }) {
  useI18n();
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [view, setView] = useState<MemoryResult>();
  const [name, setName] = useState("MEMORY.md");
  const [draft, setDraft] = useState("");
  const [version, setVersion] = useState<string>();
  const [exists, setExists] = useState(false);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<MemoryResult>();
  const [preview, setPreview] = useState<MemoryResult>();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const call = (request: MemoryRequest) =>
    window.clew.projectMemory(project!.id, request);
  async function refresh() {
    const result = await call({ op: "list" });
    if (mounted.current) setView(result);
  }
  async function load(file: string) {
    let offset = 0,
      content = "",
      revision: string | undefined,
      exists = false;
    for (;;) {
      const result = await call({ op: "read", name: file, offset });
      if (revision && revision !== result.version)
        throw Error(st("记忆已在外部修改，请重新打开"));
      revision = result.version;
      exists = result.exists === true;
      content += result.content ?? "";
      if (result.nextOffset == null) break;
      offset = result.nextOffset;
    }
    if (!mounted.current) return;
    setName(file);
    setDraft(content);
    setVersion(revision);
    setExists(exists);
    setPreview(undefined);
  }
  async function run(work: () => Promise<void>) {
    setBusy(true);
    setNotice("");
    try {
      await work();
    } catch (e) {
      setNotice(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    setView(undefined);
    setDraft("");
    setVersion(undefined);
    setExists(false);
    setPreview(undefined);
    if (project)
      void run(async () => {
        await refresh();
        await load("MEMORY.md");
      });
  }, [project?.id]);
  if (!project) return <p>{st("先打开一个工作区，再管理它的记忆。")}</p>;
  const save = () =>
    run(async () => {
      const receipt = await call({
        op: "write",
        name,
        content: draft,
        version,
      });
      // The topic is already committed; retain its new version even if index refresh fails.
      setVersion(receipt.version);
      setExists(true);
      setPreview(undefined);
      await refresh();
      setNotice(
        receipt.indexWarning
          ? st("主题已保存，但索引未更新，请整理 MEMORY.md。")
          : st("已保存；当前会话下一轮即生效。"),
      );
    });
  return (
    <section className="grid min-w-0 gap-3" aria-label={st("工作区记忆")}>
      <h2 className="flex items-center gap-2">
        <Brain size={18} />
        {st("工作区记忆")} · {project.name}
      </h2>
      <p className="text-sm text-muted">
        {st(
          "只保存在本机独立目录，不修改代码库，也不授予工具权限。不要保存密钥或凭据。",
        )}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button
          disabled={busy || !view}
          aria-pressed={view?.enabled}
          onClick={() =>
            void run(async () => {
              setView(
                await call({ op: "set_enabled", enabled: !view?.enabled }),
              );
            })
          }
        >
          {view?.enabled ? st("关闭自动记忆") : st("开启自动记忆")}
        </Button>
        <Button
          disabled={busy}
          onClick={() =>
            void run(async () => {
              await refresh();
              await load(name);
            })
          }
        >
          <RefreshCw size={16} />
          {st("重新读取")}
        </Button>
      </div>
      {view?.indexNeedsCleanup && (
        <p role="status">
          {st(
            "索引超过 200 行或 25 KiB。请精简 MEMORY.md，完整主题文件仍保留。",
          )}
        </p>
      )}
      {view?.notices?.map((item) => (
        <p key={item} className="text-sm text-muted">
          {item}
        </p>
      ))}
      <p className="break-all text-xs text-muted">{view?.directory}</p>
      <div className="flex gap-2">
        <Input
          aria-label={st("搜索记忆")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <Button
          disabled={busy || !query.trim()}
          onClick={() =>
            void run(async () =>
              setResults(await call({ op: "search", query })),
            )
          }
        >
          <Search size={16} />
          {st("检索")}
        </Button>
      </div>
      {results?.matches?.map((hit, i) => (
        <Button
          key={`${hit.name}:${hit.line}:${i}`}
          variant="ghost"
          disabled={busy}
          onClick={() => void run(() => load(hit.name))}
        >
          {hit.name}:{hit.line} {hit.text}
        </Button>
      ))}
      {results?.nextOffset != null && (
        <Button
          disabled={busy}
          onClick={() =>
            void run(async () => {
              const more = await call({
                op: "search",
                query,
                offset: results.nextOffset!,
              });
              setResults({
                ...more,
                matches: [...(results.matches ?? []), ...(more.matches ?? [])],
              });
            })
          }
        >
          {st("更多结果")}
        </Button>
      )}
      <div className="flex flex-wrap gap-2">
        {view?.files?.map((file) => (
          <Button
            key={file.name}
            variant="ghost"
            disabled={busy}
            aria-pressed={name === file.name}
            onClick={() => void run(() => load(file.name))}
          >
            {file.name}
          </Button>
        ))}
      </div>
      <Card className="grid gap-2 p-3">
        <label htmlFor="memory-name">{st("主题文件名（.md）")}</label>
        <Input
          id="memory-name"
          value={name}
          disabled={busy}
          onChange={(e) => {
            setName(e.target.value);
            setVersion(undefined);
            setExists(false);
            setPreview(undefined);
          }}
        />
        <Textarea
          aria-label={st("编辑项目记忆")}
          rows={16}
          value={draft}
          disabled={busy}
          onChange={(e) => {
            setDraft(e.target.value);
            setPreview(undefined);
          }}
        />
        <div className="flex flex-wrap gap-2">
          <Button
            disabled={busy || !name.endsWith(".md")}
            onClick={() => void save()}
          >
            <Save size={16} />
            {st("保存")}
          </Button>
          <Button
            disabled={busy || !exists || !version}
            onClick={() =>
              void run(async () => {
                const receipt = await call({
                  op: "delete",
                  name,
                  version: version!,
                });
                await refresh();
                if (receipt.indexWarning) {
                  // A damaged index may itself be unreadable; do not mask the committed deletion.
                  setName("MEMORY.md");
                  setDraft("");
                  setVersion(undefined);
                  setExists(false);
                  setPreview(undefined);
                } else {
                  await load("MEMORY.md");
                }
                setNotice(
                  receipt.indexWarning
                    ? st("主题已删除，但索引未更新，请整理 MEMORY.md。")
                    : st("记忆已删除。"),
                );
              })
            }
          >
            <Trash2 size={16} />
            {st("删除文件")}
          </Button>
          <Button
            disabled={busy || !exists || !version}
            onClick={() =>
              void run(async () =>
                setPreview(await call({ op: "preview_promote", name })),
              )
            }
          >
            <ArrowUpRight size={16} />
            {st("预览沉淀到 AGENTS.md")}
          </Button>
        </div>
      </Card>
      {preview && (
        <Card className="grid gap-2 p-3">
          <h3>
            {st("待写入：")}
            {preview.target}
          </h3>
          <Textarea
            aria-label={st("AGENTS.md 写入预览")}
            rows={12}
            value={preview.content}
            readOnly
          />
          <Button
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await call({
                  op: "confirm_promote",
                  name,
                  version: preview.version!,
                });
                setPreview(undefined);
                setNotice(st("已保留原有规则并写入项目 AGENTS.md。"));
              })
            }
          >
            {st("确认这份内容")}
          </Button>
          <Button onClick={() => setPreview(undefined)}>{st("取消")}</Button>
        </Card>
      )}
      <p role="status" className="text-sm text-muted">
        {busy ? st("处理中…") : notice}
      </p>
    </section>
  );
}
