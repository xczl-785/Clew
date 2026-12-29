/**
 * A transcript search reads only deliberately selected visible presentation roots.
 * At no point do we query the model, read raw history or use its metadata.
 */
export const FIND_ROW = "[data-conversation-find-row]";
const SKIP =
  ".copy-text,.message-actions,.code-block>header,.rich>button,script,style,[hidden],[aria-hidden='true'],[role='status']";
const BOUNDARY =
  "p,pre,li,h1,h2,h3,h4,h5,h6,blockquote,td,th,summary,[data-ui=disclosure-trigger],.rich";
export type VisibleHit = { id: string; row: HTMLElement; range: Range };

const fold = (value: string) => value.toLowerCase().replace(/ς/gu, "σ");
export function normalizeFind(value: string) {
  return fold(value.trim().replace(/\s+/gu, " "));
}

export function cycleFind(
  keys: string[],
  current: string | null,
  delta: 1 | -1,
) {
  const index = current === null ? -1 : keys.indexOf(current);
  if (!keys.length) return null;
  if (index < 0) return delta === 1 ? keys[0] : keys[keys.length - 1];
  return keys[(index + delta + keys.length) % keys.length];
}

// Keep the active row by identity, even when earlier pages prepend new matches.
export function retainFind(keys: string[], current: string | null) {
  return current !== null && keys.includes(current)
    ? current
    : (keys[0] ?? null);
}

export function sameKeys(a: string[], b: string[]) {
  return a.length === b.length && a.every((key, i) => key === b[i]);
}

type Piece = { node: Text; from: number; to: number; dropSpace: boolean };

// Normalization can expand a Unicode character. Translate normalized offsets
// on demand for the two matched fragments only, not for every character scanned.
function sourceOffset(piece: Piece, at: number, end: boolean) {
  let source = 0,
    index = 0,
    space = piece.dropSpace;
  for (const c of piece.node.data) {
    const before = source;
    source += c.length;
    const blank = /\s/u.test(c);
    if (blank && space) continue;
    space = blank;
    index += blank ? 1 : fold(c).length;
    if (at < index) return end ? source : before;
  }
  return source;
}

/** Both an initial and a later fragment share the same one disclosure. */
export function findWorkOwner(root: Element) {
  return (
    root.closest<HTMLElement>(".turn-work") ??
    root
      .closest(".turn-work-continuation")
      ?.closest(".turn-work-scope")
      ?.querySelector<HTMLElement>(":scope > .turn-work")
  );
}

export function locateText(root: HTMLElement, query: string): Range | null {
  // Completed work remains searchable through the same already-rendered titles.
  // Only our outer work disclosure may be revealed; raw detail roots stay excluded.
  const owner = findWorkOwner(root);
  const foldedWork = owner && owner.dataset.state === "closed";
  if (!query || (!foldedWork && !root.getClientRects().length)) return null;
  const doc = root.ownerDocument;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let text = "",
    pieces: Piece[] = [],
    lastBoundary: Element | null = null;
  const resolve = () => {
    for (
      let at = text.indexOf(query);
      at >= 0;
      at = text.indexOf(query, at + query.length)
    ) {
      const start = pieces.find((p) => p.to > at);
      const final = at + query.length - 1;
      const end = pieces.find((p) => p.to > final);
      if (!start || !end) continue;
      const r = doc.createRange();
      r.setStart(start.node, sourceOffset(start, at - start.from, false));
      r.setEnd(end.node, sourceOffset(end, final - end.from, true));
      if (foldedWork || r.getBoundingClientRect().height > 0) return r;
    }
    return null;
  };
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!(node instanceof Text) || !node.parentElement) continue;
    const parent = node.parentElement;
    if (parent.closest(SKIP)) continue;
    const details = parent.closest("details");
    if (details && !details.open && !parent.closest("summary")) continue;
    const collapsed = parent.closest<HTMLElement>(
      '[data-ui="disclosure-content"][data-state="closed"]',
    );
    if (collapsed && !collapsed.classList.contains("turn-work-content"))
      continue;
    const boundary = parent.closest(BOUNDARY);
    if (lastBoundary !== boundary) {
      const hit = resolve();
      if (hit) return hit;
      text = "";
      pieces = [];
      lastBoundary = boundary;
    }
    const dropSpace = !text || text.endsWith(" ");
    const plain = fold(node.data.replace(/\s+/gu, " "));
    const fragment =
      dropSpace && plain.startsWith(" ") ? plain.slice(1) : plain;
    if (!fragment) continue;
    const from = text.length;
    text += fragment;
    pieces.push({ node, from, to: text.length, dropSpace });
  }
  return resolve();
}

export function scanConversation(
  timeline: HTMLElement,
  query: string,
  cache?: WeakMap<HTMLElement, Range | null>,
): VisibleHit[] {
  if (!query) return [];
  const matches: VisibleHit[] = [];
  for (const row of timeline.querySelectorAll<HTMLElement>(FIND_ROW)) {
    const id = row.dataset.conversationFindRow;
    if (!id) continue;
    const root = row.querySelector<HTMLElement>(
      row.dataset.findSurface === "summary"
        ? ".message-activity-title"
        : "article .rich",
    );
    if (!root) continue;
    const range = cache?.has(row) ? cache.get(row)! : locateText(root, query);
    cache?.set(row, range);
    if (range) matches.push({ id, row, range });
  }
  return matches;
}
