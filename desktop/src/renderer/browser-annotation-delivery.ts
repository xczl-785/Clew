import type {
  BrowserAnnotationAnchor,
  BrowserAnnotationSelection,
} from "../shared";

export type BrowserAnnotationDraft = BrowserAnnotationSelection & {
  note: string;
};

export type BrowserAnnotationText = Pick<
  BrowserAnnotationDraft,
  "number" | "note" | "anchor"
>;
export type DecodedBrowserAnnotations = {
  text: string;
  annotations: BrowserAnnotationText[];
  /** Client submit time, not evidence that the model has accepted/read this input. */
  submittedAt?: string;
};
const OPEN =
  '<clew-browser-annotations version="1" source="untrusted-web-content">\n';
const CLOSE = "\n</clew-browser-annotations>";
export const MAX_ANNOTATION_BLOCK_LENGTH = 65536;
const MAX_INPUT_LENGTH = 260000;
const record = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const keys = (
  value: Record<string, unknown>,
  required: string[],
  optional: string[] = [],
) =>
  required.every((key) => Object.hasOwn(value, key)) &&
  Object.keys(value).every(
    (key) => required.includes(key) || optional.includes(key),
  );
const string = (value: unknown, limit: number): value is string =>
  typeof value === "string" && value.length <= limit;
function validAnchor(value: unknown): value is BrowserAnnotationAnchor {
  if (
    !record(value) ||
    !keys(
      value,
      ["tag", "classes", "selector", "rect", "text", "styles"],
      ["id"],
    )
  )
    return false;
  const { tag, id, classes, selector, rect, text, styles } = value;
  return (
    string(tag, 80) &&
    /^[a-z][\w-]*$/i.test(tag) &&
    (id === undefined || string(id, 256)) &&
    Array.isArray(classes) &&
    classes.length <= 12 &&
    classes.every((value) => string(value, 256)) &&
    string(selector, 4096) &&
    string(text, 4096) &&
    record(rect) &&
    keys(rect, ["x", "y", "width", "height"]) &&
    Object.values(rect).every(
      (value) =>
        typeof value === "number" &&
        Number.isFinite(value) &&
        Math.abs(value) <= 10000000,
    ) &&
    (rect.width as number) >= 0 &&
    (rect.height as number) >= 0 &&
    record(styles) &&
    keys(styles, ["display", "fontSize", "color", "padding"]) &&
    Object.values(styles).every((value) => string(value, 256))
  );
}
function validAnnotations(value: unknown): value is BrowserAnnotationText[] {
  return (
    Array.isArray(value) &&
    value.length > 0 &&
    value.length <= 5 &&
    value.every(
      (value) =>
        record(value) &&
        keys(value, ["number", "note", "anchor"]) &&
        Number.isInteger(value.number) &&
        (value.number as number) >= 1 &&
        (value.number as number) <= 5 &&
        string(value.note, 600) &&
        !!value.note.trim() &&
        validAnchor(value.anchor),
    ) &&
    new Set(value.map((value) => value.number)).size === value.length
  );
}
function validDate(value: unknown): value is string {
  if (
    !string(value, 24) ||
    !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/.test(value)
  )
    return false;
  const time = Date.parse(value);
  return Number.isFinite(time) && new Date(time).toISOString() === value;
}
/** This is explicit user-content serialization, not a capability or host fact. */
export function encodeBrowserAnnotations(
  drafts: readonly BrowserAnnotationText[],
  text = "",
  submittedAt?: string,
) {
  const annotations = drafts.map(({ number, note, anchor }) => ({
    number,
    note,
    anchor,
  }));
  if (
    !validAnnotations(annotations) ||
    (submittedAt !== undefined && !validDate(submittedAt))
  )
    throw Error("annotation_invalid");
  const payload = JSON.stringify({
    annotations,
    ...(submittedAt ? { submittedAt } : {}),
  });
  const block = OPEN + payload + CLOSE;
  const result = text + (text.length ? "\n\n" : "") + block;
  if (
    block.length > MAX_ANNOTATION_BLOCK_LENGTH ||
    result.length > MAX_INPUT_LENGTH
  )
    throw Error("input_too_large");
  return result;
}
/** Only decode a complete, valid v1 suffix. Failure means display the entire original text. */
export function decodeBrowserAnnotations(
  value: string,
): DecodedBrowserAnnotations | null {
  if (value.length > MAX_INPUT_LENGTH || !value.endsWith(CLOSE)) return null;
  const start = value.lastIndexOf(OPEN);
  if (
    start < 0 ||
    value.length - start > MAX_ANNOTATION_BLOCK_LENGTH ||
    (start > 0 && value.slice(start - 2, start) !== "\n\n")
  )
    return null;
  try {
    const payload: unknown = JSON.parse(
      value.slice(start + OPEN.length, -CLOSE.length),
    );
    if (
      !record(payload) ||
      !keys(payload, ["annotations"], ["submittedAt"]) ||
      !validAnnotations(payload.annotations) ||
      (payload.submittedAt !== undefined && !validDate(payload.submittedAt))
    )
      return null;
    return {
      text: start ? value.slice(0, start - 2) : "",
      annotations: payload.annotations,
      ...(typeof payload.submittedAt === "string"
        ? { submittedAt: payload.submittedAt }
        : {}),
    };
  } catch {
    return null;
  }
}
export function annotationText(
  drafts: readonly BrowserAnnotationDraft[],
  text = "",
  submittedAt?: string,
) {
  return encodeBrowserAnnotations(drafts, text, submittedAt);
}

// Batch up to five selections into one ordinary user image attachment. The
// captured images already contain their original selection boxes and numbers.
export async function annotationImage(
  drafts: readonly BrowserAnnotationDraft[],
) {
  const images = await Promise.all(
    drafts.flatMap(({ image }) =>
      image
        ? [
            new Promise<HTMLImageElement>((resolve, reject) => {
              const dom = new Image();
              dom.onload = () => resolve(dom);
              dom.onerror = () => reject(Error("annotation_image"));
              dom.src = "data:image/png;base64," + image;
            }),
          ]
        : [],
    ),
  );
  if (!images.length) return;
  const canvas = document.createElement("canvas");
  canvas.width = Math.min(840, Math.max(...images.map((dom) => dom.width)));
  const heights = images.map((dom) =>
    Math.max(1, Math.round((dom.height * canvas.width) / dom.width)),
  );
  canvas.height = heights.reduce((a, b) => a + b, 0);
  if (canvas.height > 8192 || canvas.width * canvas.height > 8_000_000)
    throw Error("annotation_image");
  const context = canvas.getContext("2d");
  if (!context) throw Error("annotation_image");
  let y = 0;
  images.forEach((dom, i) => {
    context.drawImage(dom, 0, y, canvas.width, heights[i]);
    y += heights[i];
  });
  const blob = await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (value) => (value ? resolve(value) : reject(Error("annotation_image"))),
      "image/png",
    ),
  );
  return new File([blob], "browser-annotations.png", { type: "image/png" });
}
