import { useEffect, useRef, useState } from "react";
import {
  Compartment,
  EditorState,
  type Range,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  placeholder as cmPlaceholder,
  WidgetType,
} from "@codemirror/view";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import {
  HighlightStyle,
  syntaxHighlighting,
  syntaxTree,
} from "@codemirror/language";
import { markdown } from "@codemirror/lang-markdown";
import { GFM } from "@lezer/markdown";
import { tags } from "@lezer/highlight";
import { useI18n } from "./i18n";
import { Button } from "./ui";

function selectionIntersects(
  state: EditorState,
  from: number,
  to: number,
): boolean {
  for (const range of state.selection.ranges) {
    if (range.from <= to && range.to >= from) return true;
  }
  return false;
}

function selectionOnLine(state: EditorState, pos: number): boolean {
  const line = state.doc.lineAt(pos);
  return selectionIntersects(state, line.from, line.to);
}

class BulletWidget extends WidgetType {
  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-md-bullet";
    span.textContent = "•";
    return span;
  }
}

class HrWidget extends WidgetType {
  toDOM() {
    const hr = document.createElement("div");
    hr.className = "cm-md-hr";
    return hr;
  }
}

function parseTableRow(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split("|").map((cell) => cell.trim());
}

function renderInlineCell(container: HTMLElement, text: string) {
  // Lightweight safe inline renderer for bold and inline code inside table cells.
  const tokenPattern = /(\*\*[^*]+\*\*|`[^`]+`|\*[^*]+\*)/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = tokenPattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      container.appendChild(
        document.createTextNode(text.slice(lastIndex, match.index)),
      );
    }
    const token = match[0];
    if (token.startsWith("**") && token.endsWith("**")) {
      const strong = document.createElement("strong");
      strong.textContent = token.slice(2, -2);
      container.appendChild(strong);
    } else if (token.startsWith("`") && token.endsWith("`")) {
      const code = document.createElement("code");
      code.textContent = token.slice(1, -1);
      container.appendChild(code);
    } else if (token.startsWith("*") && token.endsWith("*")) {
      const em = document.createElement("em");
      em.textContent = token.slice(1, -1);
      container.appendChild(em);
    }
    lastIndex = match.index + token.length;
  }
  if (lastIndex < text.length) {
    container.appendChild(document.createTextNode(text.slice(lastIndex)));
  }
}

class TableWidget extends WidgetType {
  constructor(
    readonly source: string,
    readonly tableFrom: number,
  ) {
    super();
  }

  eq(other: TableWidget) {
    return this.source === other.source && this.tableFrom === other.tableFrom;
  }

  toDOM(view: EditorView) {
    const wrapper = document.createElement("div");
    wrapper.className = "cm-md-table-wrap";
    wrapper.addEventListener("mousedown", (event) => {
      event.preventDefault();
      view.dispatch({
        selection: { anchor: this.tableFrom },
      });
      view.focus();
    });

    const lines = this.source
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    if (lines.length < 2) {
      wrapper.textContent = this.source;
      return wrapper;
    }

    const headers = parseTableRow(lines[0]!);
    const bodyRows = lines.slice(2).map(parseTableRow);

    const table = document.createElement("table");
    table.className = "cm-md-table";

    const thead = document.createElement("thead");
    const headRow = document.createElement("tr");
    for (const cell of headers) {
      const th = document.createElement("th");
      renderInlineCell(th, cell);
      headRow.appendChild(th);
    }
    thead.appendChild(headRow);
    table.appendChild(thead);

    if (bodyRows.length > 0) {
      const tbody = document.createElement("tbody");
      for (const row of bodyRows) {
        const tr = document.createElement("tr");
        for (let i = 0; i < headers.length; i++) {
          const td = document.createElement("td");
          renderInlineCell(td, row[i] ?? "");
          tr.appendChild(td);
        }
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
    }

    wrapper.appendChild(table);
    return wrapper;
  }

  ignoreEvent() {
    return true;
  }
}

function buildLivePreviewDecorations(state: EditorState): DecorationSet {
  const decorations: Range<Decoration>[] = [];
  const doc = state.doc;
  const skippedRanges: Array<{ from: number; to: number }> = [];

  const inSkipped = (from: number, to: number) =>
    skippedRanges.some((r) => from >= r.from && to <= r.to);

  syntaxTree(state).iterate({
    enter(node) {
      const { name, from, to } = node;
      if (inSkipped(from, to)) return false;

      if (name === "Table") {
        if (!selectionIntersects(state, from, to)) {
          const text = doc.sliceString(from, to);
          const lines = text.split(/\r?\n/).filter((l) => l.trim().length > 0);
          if (lines.length >= 2) {
            decorations.push(
              Decoration.replace({
                widget: new TableWidget(text, from),
                block: true,
              }).range(from, to),
            );
            skippedRanges.push({ from, to });
            return false;
          }
        }
        return;
      }

      if (name.startsWith("ATXHeading")) {
        const level = name.slice("ATXHeading".length);
        const line = doc.lineAt(from);
        decorations.push(
          Decoration.line({ class: `cm-md-h cm-md-h${level}` }).range(
            line.from,
          ),
        );
        return;
      }

      if (name === "HeaderMark") {
        if (!selectionOnLine(state, from)) {
          const after = doc.sliceString(to, Math.min(to + 1, doc.length));
          const hideTo = after === " " ? to + 1 : to;
          decorations.push(Decoration.replace({}).range(from, hideTo));
        }
        return;
      }

      if (name === "StrongEmphasis") {
        decorations.push(
          Decoration.mark({ class: "cm-md-strong" }).range(from, to),
        );
        if (!selectionIntersects(state, from, to)) {
          node.node.getChildren("EmphasisMark").forEach((mark) => {
            decorations.push(Decoration.replace({}).range(mark.from, mark.to));
          });
        }
        return;
      }

      if (name === "Emphasis") {
        decorations.push(
          Decoration.mark({ class: "cm-md-em" }).range(from, to),
        );
        if (!selectionIntersects(state, from, to)) {
          node.node.getChildren("EmphasisMark").forEach((mark) => {
            decorations.push(Decoration.replace({}).range(mark.from, mark.to));
          });
        }
        return;
      }

      if (name === "Strikethrough") {
        decorations.push(
          Decoration.mark({ class: "cm-md-strike" }).range(from, to),
        );
        if (!selectionIntersects(state, from, to)) {
          node.node.getChildren("StrikethroughMark").forEach((mark) => {
            decorations.push(Decoration.replace({}).range(mark.from, mark.to));
          });
        }
        return;
      }

      if (name === "InlineCode") {
        decorations.push(
          Decoration.mark({ class: "cm-md-inline-code" }).range(from, to),
        );
        if (!selectionIntersects(state, from, to)) {
          node.node.getChildren("CodeMark").forEach((mark) => {
            decorations.push(Decoration.replace({}).range(mark.from, mark.to));
          });
        }
        return;
      }

      if (name === "ListMark") {
        const markText = doc.sliceString(from, to);
        if (
          (markText === "-" || markText === "*" || markText === "+") &&
          !selectionOnLine(state, from)
        ) {
          decorations.push(
            Decoration.replace({ widget: new BulletWidget() }).range(from, to),
          );
        }
        return;
      }

      if (name === "Blockquote") {
        const startLine = doc.lineAt(from).number;
        const endLine = doc.lineAt(to).number;
        for (let ln = startLine; ln <= endLine; ln++) {
          const line = doc.line(ln);
          decorations.push(
            Decoration.line({ class: "cm-md-quote-line" }).range(line.from),
          );
        }
        return;
      }

      if (name === "QuoteMark") {
        if (!selectionOnLine(state, from)) {
          const after = doc.sliceString(to, Math.min(to + 1, doc.length));
          const hideTo = after === " " ? to + 1 : to;
          decorations.push(Decoration.replace({}).range(from, hideTo));
        }
        return;
      }

      if (name === "HorizontalRule") {
        if (!selectionOnLine(state, from)) {
          decorations.push(
            Decoration.replace({ widget: new HrWidget() }).range(from, to),
          );
        }
        return;
      }

      if (name === "FencedCode") {
        const startLine = doc.lineAt(from).number;
        const endLine = doc.lineAt(to).number;
        for (let ln = startLine; ln <= endLine; ln++) {
          const line = doc.line(ln);
          decorations.push(
            Decoration.line({ class: "cm-md-codeblock-line" }).range(line.from),
          );
        }
        return;
      }

      if (name === "Comment" || name === "HTMLBlock" || name === "HTMLTag") {
        decorations.push(
          Decoration.mark({ class: "cm-md-comment" }).range(from, to),
        );
      }
    },
  });

  return Decoration.set(decorations, true);
}

const livePreviewField = StateField.define<DecorationSet>({
  create(state) {
    return buildLivePreviewDecorations(state);
  },
  update(value, tr) {
    if (tr.docChanged || tr.selection) {
      return buildLivePreviewDecorations(tr.state);
    }
    return value;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const markdownHighlightStyle = HighlightStyle.define([
  { tag: tags.heading, fontWeight: "650", color: "var(--ui-primary)" },
  { tag: tags.strong, fontWeight: "650" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  {
    tag: tags.monospace,
    fontFamily: "var(--ui-font-mono)",
    color: "var(--ui-primary)",
  },
  {
    tag: [tags.processingInstruction, tags.punctuation, tags.meta],
    color: "var(--ui-muted)",
  },
  { tag: tags.comment, color: "var(--ui-muted)" },
  { tag: tags.link, color: "var(--ui-accent)" },
]);

function toggleWrap(view: EditorView, marker: string): boolean {
  const { state } = view;
  const { from, to } = state.selection.main;
  const selected = state.doc.sliceString(from, to);
  const len = marker.length;

  // Unwrap if the marker is right around the selection.
  if (
    from >= len &&
    to + len <= state.doc.length &&
    state.doc.sliceString(from - len, from) === marker &&
    state.doc.sliceString(to, to + len) === marker
  ) {
    view.dispatch({
      changes: [
        { from: from - len, to: from, insert: "" },
        { from: to, to: to + len, insert: "" },
      ],
      selection: { anchor: from - len, head: to - len },
    });
    view.focus();
    return true;
  }

  // Unwrap if the selection itself includes the markers.
  if (
    selected.length >= len * 2 &&
    selected.startsWith(marker) &&
    selected.endsWith(marker)
  ) {
    const inner = selected.slice(len, selected.length - len);
    view.dispatch({
      changes: { from, to, insert: inner },
      selection: { anchor: from, head: from + inner.length },
    });
    view.focus();
    return true;
  }

  const insert = `${marker}${selected}${marker}`;
  view.dispatch({
    changes: { from, to, insert },
    selection: { anchor: from + len, head: from + len + selected.length },
  });
  view.focus();
  return true;
}

function toggleLinePrefix(view: EditorView, prefix: string): boolean {
  const { state } = view;
  const { from, to } = state.selection.main;
  const startLine = state.doc.lineAt(from).number;
  const endLine = state.doc.lineAt(to).number;
  const lines = [];
  for (let ln = startLine; ln <= endLine; ln++) {
    lines.push(state.doc.line(ln));
  }
  const allHave = lines.every((line) => line.text.startsWith(prefix));
  const changes = lines.map((line) =>
    allHave
      ? { from: line.from, to: line.from + prefix.length, insert: "" }
      : { from: line.from, to: line.from, insert: prefix },
  );
  view.dispatch({ changes });
  view.focus();
  return true;
}

export function MarkdownRulesEditor({
  id,
  ariaLabel,
  value,
  placeholder,
  disabled,
  mode,
  onChange,
  onSave,
}: {
  id: string;
  ariaLabel: string;
  value: string;
  placeholder: string;
  disabled: boolean;
  mode: "preview" | "source";
  onChange: (next: string) => void;
  onSave: () => void;
}) {
  const t = useI18n();
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  onChangeRef.current = onChange;
  onSaveRef.current = onSave;

  const modeCompartment = useRef(new Compartment());
  const editableCompartment = useRef(new Compartment());
  const placeholderCompartment = useRef(new Compartment());
  const [hasSelection, setHasSelection] = useState(false);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const state = EditorState.create({
      doc: value,
      extensions: [
        history(),
        EditorView.lineWrapping,
        markdown({ extensions: [GFM] }),
        syntaxHighlighting(markdownHighlightStyle),
        modeCompartment.current.of(mode === "preview" ? livePreviewField : []),
        editableCompartment.current.of([
          EditorView.editable.of(!disabled),
          EditorState.readOnly.of(disabled),
        ]),
        placeholderCompartment.current.of(cmPlaceholder(placeholder)),
        keymap.of([
          {
            key: "Mod-s",
            run: () => {
              onSaveRef.current();
              return true;
            },
          },
          {
            key: "Mod-b",
            run: (view) => toggleWrap(view, "**"),
          },
          {
            key: "Mod-i",
            run: (view) => toggleWrap(view, "*"),
          },
          {
            key: "Mod-`",
            run: (view) => toggleWrap(view, "`"),
          },
          indentWithTab,
          ...historyKeymap,
          ...defaultKeymap,
        ]),
        EditorView.contentAttributes.of({
          id,
          "aria-label": ariaLabel,
          spellcheck: "false",
        }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            onChangeRef.current(update.state.doc.toString());
          }
          if (update.selectionSet || update.focusChanged) {
            const sel = update.state.selection.main;
            setHasSelection(!sel.empty);
          }
        }),
      ],
    });

    const view = new EditorView({ state, parent: host });
    viewRef.current = view;
    return () => {
      view.destroy();
      viewRef.current = null;
    };
  }, []);

  // Sync external value changes (e.g. reload or cancel) without recreating the editor.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (current !== value) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: value },
      });
    }
  }, [value]);

  // Toggle Live Preview vs Source mode cleanly without losing cursor or history.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: modeCompartment.current.reconfigure(
        mode === "preview" ? livePreviewField : [],
      ),
    });
  }, [mode]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: editableCompartment.current.reconfigure([
        EditorView.editable.of(!disabled),
        EditorState.readOnly.of(disabled),
      ]),
    });
  }, [disabled]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: placeholderCompartment.current.reconfigure(
        cmPlaceholder(placeholder),
      ),
    });
  }, [placeholder]);

  function runFormat(action: (view: EditorView) => void) {
    const view = viewRef.current;
    if (!view || disabled) return;
    action(view);
  }

  return (
    <div
      className="cba-md-editor-shell relative flex min-h-0 min-w-0 flex-col overflow-hidden rounded-[8px] border border-solid border-subtle bg-surface transition-colors duration-[120ms] focus-within:border-focus focus-within:ring-1 focus-within:ring-focus group/editor"
      data-mode={mode}
      data-disabled={disabled ? "true" : "false"}
    >
      {hasSelection && !disabled && (
        <div
          className="cba-md-format-bar flex shrink-0 items-center gap-0.5 border-0 border-b border-solid border-subtle bg-canvas px-2 py-[5px]"
          role="toolbar"
          aria-label={t(
            "Markdown 格式",
            "Markdown formatting",
            "Markdown 格式",
          )}
          onMouseDown={(e) => e.preventDefault()}
        >
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t("标题", "Heading", "標題")}
            onClick={() => runFormat((v) => toggleLinePrefix(v, "## "))}
          >
            H2
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t("加粗 (Ctrl+B)", "Bold (Ctrl+B)", "粗體 (Ctrl+B)")}
            onClick={() => runFormat((v) => toggleWrap(v, "**"))}
          >
            <strong>B</strong>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t("斜体 (Ctrl+I)", "Italic (Ctrl+I)", "斜體 (Ctrl+I)")}
            onClick={() => runFormat((v) => toggleWrap(v, "*"))}
          >
            <em>I</em>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t(
              "行内代码 (Ctrl+`)",
              "Inline code (Ctrl+`)",
              "行內程式碼 (Ctrl+`)",
            )}
            onClick={() => runFormat((v) => toggleWrap(v, "`"))}
          >
            {"</>"}
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t("无序列表", "Bullet list", "項目符號清單")}
            onClick={() => runFormat((v) => toggleLinePrefix(v, "- "))}
          >
            •
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-6 min-w-7 rounded-[5px] border-0 px-[7px] text-xs leading-none text-muted hover:text-primary"
            title={t("引用", "Blockquote", "引用")}
            onClick={() => runFormat((v) => toggleLinePrefix(v, "> "))}
          >
            “
          </Button>
        </div>
      )}
      <div
        className="cba-md-editor-host min-h-0 min-w-0 flex-1 [&_.cm-editor]:h-full [&_.cm-editor]:min-h-0 [&_.cm-editor]:max-h-none [&_.cm-editor]:bg-transparent [&_.cm-editor]:font-sans [&_.cm-editor]:text-base [&_.cm-editor]:text-primary ui-scaled:[&_.cm-editor]:text-[length:var(--desktop-ui-font)] [.cba-md-editor-shell[data-mode=source]_&_.cm-editor]:font-mono [.cba-md-editor-shell[data-mode=source]_&_.cm-editor]:text-sm code-scaled:[.cba-md-editor-shell[data-mode=source]_&_.cm-editor]:text-[length:var(--desktop-code-font)]
        [&_.cm-scroller]:overflow-auto [&_.cm-scroller]:px-4 [&_.cm-scroller]:py-3.5 [&_.cm-scroller]:leading-[1.65] [&_.cm-scroller]:[font-family:inherit] [&_.cm-scroller]:[scrollbar-width:thin] [&_.cm-focused]:outline-none [&_.cm-content]:p-0 [&_.cm-content]:caret-primary [&_.cm-line]:px-0 [&_.cm-line]:py-px [&_.cm-placeholder]:text-muted [&_.cm-placeholder]:opacity-80
        [&_.cm-md-h]:pt-2 [&_.cm-md-h]:pb-[3px] [&_.cm-md-h]:font-[650] [&_.cm-md-h]:leading-[1.35] [&_.cm-md-h1]:text-[1.45em] [&_.cm-md-h2]:text-[1.25em] [&_.cm-md-h3]:text-[1.1em] [&_.cm-md-strong]:font-[650] [&_.cm-md-em]:italic [&_.cm-md-strike]:line-through [&_.cm-md-strike]:opacity-70
        [&_.cm-md-inline-code]:rounded-[4px] [&_.cm-md-inline-code]:bg-active [&_.cm-md-inline-code]:px-[5px] [&_.cm-md-inline-code]:py-px [&_.cm-md-inline-code]:font-mono [&_.cm-md-inline-code]:text-[0.9em]
        [&_.cm-md-bullet]:inline-block [&_.cm-md-bullet]:w-[1em] [&_.cm-md-bullet]:font-semibold [&_.cm-md-bullet]:text-muted
        [&_.cm-md-quote-line]:border-0 [&_.cm-md-quote-line]:border-s-[3px] [&_.cm-md-quote-line]:border-solid [&_.cm-md-quote-line]:border-subtle [&_.cm-md-quote-line]:ps-3 [&_.cm-md-quote-line]:text-muted
        [&_.cm-md-codeblock-line]:bg-active/50 [&_.cm-md-codeblock-line]:px-2.5 [&_.cm-md-codeblock-line]:font-mono [&_.cm-md-codeblock-line]:text-[12.5px] code-scaled:[&_.cm-md-codeblock-line]:text-[length:var(--desktop-code-font)]
        [&_.cm-md-comment]:font-mono [&_.cm-md-comment]:text-[0.88em] [&_.cm-md-comment]:text-muted [&_.cm-md-hr]:my-2.5 [&_.cm-md-hr]:h-px [&_.cm-md-hr]:bg-subtle
        [&_.cm-md-table-wrap]:my-2 [&_.cm-md-table-wrap]:cursor-text [&_.cm-md-table-wrap]:overflow-x-auto [&_.cm-md-table]:w-full [&_.cm-md-table]:border-collapse [&_.cm-md-table]:text-sm
        [&_.cm-md-table_:is(th,td)]:border-0 [&_.cm-md-table_:is(th,td)]:border-b [&_.cm-md-table_:is(th,td)]:border-solid [&_.cm-md-table_:is(th,td)]:border-subtle [&_.cm-md-table_:is(th,td)]:px-2.5 [&_.cm-md-table_:is(th,td)]:py-[7px] [&_.cm-md-table_:is(th,td)]:text-left [&_.cm-md-table_:is(th,td)]:align-top
        [&_.cm-md-table_th]:border-b-[1.5px] [&_.cm-md-table_th]:font-semibold [&_.cm-md-table_th]:text-primary [&_.cm-md-table_code]:rounded-[4px] [&_.cm-md-table_code]:bg-active [&_.cm-md-table_code]:px-1 [&_.cm-md-table_code]:py-px [&_.cm-md-table_code]:font-mono [&_.cm-md-table_code]:text-[0.9em]"
        ref={hostRef}
      />
    </div>
  );
}
