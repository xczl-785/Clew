import type {
  BrowserAnnotationSelection,
  BrowserPreviewEvent,
  BrowserPreviewRect,
} from "../shared.ts";
import type { AnnotationSurfaceState } from "./browser-annotation-editor.ts";

export function previewViewBounds(
  bounds: BrowserPreviewRect,
  width: number,
  height: number,
  zoom: number,
) {
  const clamp = (v: number, limit: number) =>
    Math.max(0, Math.min(limit, Math.round(v * zoom)));
  const x = clamp(bounds.x, width);
  const y = clamp(bounds.y, height);
  const w = clamp(bounds.x + bounds.width, width) - x;
  const h = clamp(bounds.y + bounds.height, height) - y;
  if (w <= 0 || h <= 0) return undefined;
  return { x, y, width: w, height: h };
}

type Drafts = ReadonlyMap<number, BrowserAnnotationSelection> | undefined;

export function annotationDraftEvent(
  id: string,
  documentRevision: number,
  drafts: Drafts,
  pick: { active: boolean; suspended?: boolean; editing?: unknown } | undefined,
  available: boolean,
): BrowserPreviewEvent {
  return {
    id,
    kind: "annotation-drafts",
    documentRevision,
    drafts: [...(drafts?.values() ?? [])],
    active: !!pick?.active && !pick.suspended,
    editing: !!pick?.editing,
    available,
  };
}

export function annotationEditorState(
  locale: AnnotationSurfaceState["locale"],
  theme: AnnotationSurfaceState["theme"],
  drafts: Drafts,
  pick: Pick<
    AnnotationSurfaceState,
    "active" | "hidden" | "layout" | "editing"
  >,
  zoom: number,
): AnnotationSurfaceState {
  return {
    locale,
    theme,
    active: pick.active,
    hidden: pick.hidden,
    drafts: [...(drafts?.values() ?? [])].map(
      ({ image: _image, ...draft }) => draft,
    ),
    layout: pick.layout,
    zoom,
    ...(pick.editing
      ? {
          editing: {
            ...pick.editing,
            selection: { ...pick.editing.selection, image: undefined },
          },
        }
      : {}),
  };
}
