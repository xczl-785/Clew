import { useLanguage } from "./i18n";
import { settingsText as st } from "./settings-locales";
import React, { useEffect, useRef, useState } from "react";

export type ProtectedKeyDraft = {
  serviceId?: string;
  backend?: string;
  baseUrl?: string;
};
type Bounds = { x: number; y: number; width: number; height: number };
type Status = { ready: boolean; hasValue: boolean };
/** This interface intentionally cannot read, submit, or set credential text. */
export interface ProtectedKeyFieldAPI {
  protectedKeyMount(
    projectId: string | undefined,
    version: string,
    draft: ProtectedKeyDraft,
    fieldId: string,
    bounds: Bounds,
  ): Promise<Status>;
  protectedKeyPosition(
    fieldId: string,
    bounds: Bounds | null,
    sequence: number,
  ): Promise<void>;
  protectedKeyClear(fieldId: string): Promise<void>;
  protectedKeyUnmount(fieldId: string): Promise<void>;
  protectedKeyStatus(fieldId: string): Promise<Status>;
  protectedKeyFocus?(fieldId: string): Promise<void>;
  protectedKeyTheme?(
    fieldId: string,
    theme: "light" | "dark" | "system",
  ): Promise<void>;
  onProtectedKeyTab?(
    listener: (notice: { fieldId: string; backward: boolean }) => void,
  ): () => void;
}

/** No password input in this document: the visible control belongs to another WebContents. */
export function ProtectedKeyField({
  api,
  projectId,
  version,
  draft,
  onChange,
  disabled = false,
  bearer = false,
}: {
  api: ProtectedKeyFieldAPI;
  projectId?: string;
  version: string;
  draft: ProtectedKeyDraft;
  onChange?: (hasValue: boolean) => void;
  disabled?: boolean;
  bearer?: boolean;
}) {
  useLanguage();
  const element = useRef<HTMLDivElement>(null);
  const mountedId = useRef<string | null>(null);
  const changed = useRef(onChange);
  const blocked = useRef(disabled);
  changed.current = onChange;
  blocked.current = disabled;
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");
  const scope = JSON.stringify([
    projectId,
    version,
    draft.serviceId,
    draft.backend,
    draft.baseUrl,
  ]);

  useEffect(() => {
    const target = element.current;
    if (!target) return;
    const fieldId = crypto.randomUUID();
    const [project, expected, serviceId, backend, baseUrl] = JSON.parse(
      scope,
    ) as (string | null)[];
    const input: ProtectedKeyDraft = {
      ...(serviceId === null ? {} : { serviceId }),
      ...(backend === null ? {} : { backend }),
      ...(baseUrl === null ? {} : { baseUrl }),
    };
    let failed = false;
    let live = true,
      mounted = false,
      mounting = false,
      sequence = 0,
      polling = false;
    let raf = 0;
    let previousValue = false;
    setState("loading");
    changed.current?.(false);
    const publish = (status: Status) => {
      if (!live || failed) return;
      setState(status.ready ? "ready" : "loading");
      if (status.hasValue !== previousValue) {
        previousValue = status.hasValue;
        changed.current?.(status.hasValue);
      }
    };
    const rectangle = (): Bounds | null => {
      if (
        !target.isConnected ||
        document.visibilityState !== "visible" ||
        blocked.current ||
        document.querySelector('[data-ui="select-content"][data-state="open"]')
      )
        return null;
      const rect = target.getBoundingClientRect();
      if (
        rect.width < 100 ||
        rect.width > 1200 ||
        rect.height < 30 ||
        rect.height > 56 ||
        rect.left < 0 ||
        rect.top < 0 ||
        rect.right > innerWidth ||
        rect.bottom > innerHeight
      )
        return null;
      // A native view is above DOM content: hide it when clipped or covered.
      for (
        let parent = target.parentElement;
        parent;
        parent = parent.parentElement
      ) {
        const css = getComputedStyle(parent);
        if (css.visibility === "hidden" || css.display === "none") return null;
        const clip = parent.getBoundingClientRect();
        if (
          (/auto|scroll|hidden|clip/.test(css.overflowY) &&
            (rect.top < clip.top || rect.bottom > clip.bottom)) ||
          (/auto|scroll|hidden|clip/.test(css.overflowX) &&
            (rect.left < clip.left || rect.right > clip.right))
        )
          return null;
      }
      for (const [x, y] of [
        [rect.left + 3, rect.top + 3],
        [rect.right - 3, rect.top + 3],
        [rect.left + 3, rect.bottom - 3],
        [rect.right - 3, rect.bottom - 3],
        [rect.left + rect.width / 2, rect.top + rect.height / 2],
      ]) {
        const top = document.elementFromPoint(x, y);
        if (!top || !(top === target || target.contains(top))) return null;
      }
      return {
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      };
    };
    const fail = () => {
      if (live && !failed) {
        failed = true;
        mountedId.current = null;
        setState("failed");
        changed.current?.(false);
        void api.protectedKeyUnmount(fieldId).catch(() => {});
      }
    };
    let lastTheme: string | undefined;
    const syncTheme = () => {
      if (!mounted || !live || failed) return;
      const raw = document.documentElement.dataset.theme;
      const theme = raw === "light" || raw === "dark" ? raw : "system";
      if (theme === lastTheme) return;
      lastTheme = theme;
      void api.protectedKeyTheme?.(fieldId, theme).catch(fail);
    };
    const position = (bounds: Bounds | null) => {
      if (!mounted || !live || failed) return;
      void api.protectedKeyPosition(fieldId, bounds, ++sequence).catch(fail);
    };
    const update = async () => {
      if (!live || failed) return;
      const bounds = rectangle();
      if (!mounted && !mounting && bounds) {
        mounting = true;
        try {
          const status = await api.protectedKeyMount(
            project ?? undefined,
            expected!,
            input,
            fieldId,
            bounds,
          );
          if (!live) {
            void api.protectedKeyUnmount(fieldId).catch(() => {});
            return;
          }
          mounted = true;
          mountedId.current = fieldId;
          publish(status);
          syncTheme();
          position(rectangle());
        } catch {
          fail();
        } finally {
          mounting = false;
        }
      } else position(bounds);
      if (mounted && !polling) {
        polling = true;
        try {
          publish(await api.protectedKeyStatus(fieldId));
        } catch {
          fail();
        } finally {
          polling = false;
        }
      }
    };
    const schedule = () => {
      // Revoke stale coordinates first; never leave the view over scrolled content.
      position(null);
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        void update();
      });
    };
    const themeObserver = new MutationObserver(syncTheme);
    themeObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
    const observer = new ResizeObserver(schedule);
    observer.observe(target);
    // Radix panels are in DOM portals, below the native credential view.
    // Revoke the native rectangle immediately when the top overlay changes.
    const topOverlay = () =>
      [
        ...document.querySelectorAll(
          '[data-ui="dialog-content"][data-state="open"], [data-ui="select-content"][data-state="open"]',
        ),
      ].at(-1);
    let previousOverlay = topOverlay();
    const overlayObserver = new MutationObserver(() => {
      const next = topOverlay();
      if (next === previousOverlay) return;
      previousOverlay = next;
      schedule();
    });
    overlayObserver.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["data-state"],
    });
    document.addEventListener("scroll", schedule, true);
    document.addEventListener("visibilitychange", schedule);
    window.addEventListener("resize", schedule);
    window.addEventListener("focus", schedule);
    const interval = setInterval(() => {
      void update();
    }, 350);
    const offTab = api.onProtectedKeyTab?.((notice) => {
      if (!live || notice.fieldId !== fieldId) return;
      const root = target.closest('[role="dialog"]') ?? document;
      const focusables = [
        ...root.querySelectorAll<HTMLElement>(
          'button,input,select,textarea,a[href],[tabindex="0"]',
        ),
      ].filter(
        (node) =>
          !node.matches(":disabled,[aria-hidden=true]") &&
          node.getClientRects().length > 0,
      );
      const at = focusables.indexOf(target);
      const next = focusables[at + (notice.backward ? -1 : 1)];
      next?.focus();
    });
    void update();
    return () => {
      live = false;
      if (mountedId.current === fieldId) mountedId.current = null;
      clearInterval(interval);
      cancelAnimationFrame(raf);
      observer.disconnect();
      overlayObserver.disconnect();
      themeObserver.disconnect();
      document.removeEventListener("scroll", schedule, true);
      document.removeEventListener("visibilitychange", schedule);
      window.removeEventListener("resize", schedule);
      window.removeEventListener("focus", schedule);
      offTab?.();
      void api.protectedKeyUnmount(fieldId).catch(() => {});
    };
  }, [api, scope]);

  return (
    <div
      ref={element}
      className="protected-key-field group/key relative box-border h-[38.6px] min-h-[38.6px] w-full max-w-[1200px] overflow-hidden rounded-control border border-control bg-raised outline-none"
      data-state={state}
      data-protected-key-field="true"
      role="group"
      aria-label={bearer ? "Bearer token" : "API Key"}
      aria-busy={state === "loading"}
      aria-disabled={disabled || state !== "ready"}
      tabIndex={disabled ? -1 : 0}
      onFocus={() => {
        if (mountedId.current && !disabled)
          void api.protectedKeyFocus?.(mountedId.current).catch(() => {});
      }}
    >
      <span
        className="protected-key-placeholder block truncate px-2.5 py-2 font-sans text-sm leading-5 text-muted group-data-[state=failed]/key:text-xs group-data-[state=failed]/key:text-danger"
        aria-live="polite"
      >
        {disabled
          ? st("保存中…")
          : state === "failed"
            ? st("受保护输入暂不可用，请重新打开表单")
            : state === "loading"
              ? st("准备输入…")
              : bearer
                ? "Bearer token"
                : "sk-..."}
      </span>
    </div>
  );
}
