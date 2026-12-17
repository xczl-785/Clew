import { type ComponentProps, useEffect, useId, useRef, useState } from "react";
import { Icon } from "./parts";

type Action = {
  id?: string;
  label: string;
  icon?: ComponentProps<typeof Icon>["n"];
  danger?: boolean;
  disabled?: boolean;
  run: (trigger: HTMLButtonElement) => void;
};

export function PluginActionMenu({
  label,
  triggerText,
  testId,
  disabled,
  actions,
}: {
  label: string;
  triggerText?: string;
  testId?: string;
  disabled: boolean;
  actions: Action[];
}) {
  const anchor = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const id = useId();
  const [position, place] = useState<{
    top: number;
    left: number;
    last: boolean;
    width: number;
  }>();
  const open = (last = false) => {
    if (!anchor.current || disabled) return;
    const rect = anchor.current.getBoundingClientRect();
    const width = Math.min(triggerText ? 154 : 140, window.innerWidth - 16);
    const height = actions.length * 32 + 21;
    place({
      top:
        rect.bottom + height + 10 > window.innerHeight
          ? Math.max(8, rect.top - height)
          : rect.bottom + 5,
      left: Math.max(
        8,
        Math.min(window.innerWidth - width - 8, rect.right - width),
      ),
      width,
      last,
    });
  };
  const close = (restore: boolean) => {
    place(undefined);
    if (restore) anchor.current?.focus({ preventScroll: true });
  };
  useEffect(() => {
    if (!position) return;
    const items = menu.current?.querySelectorAll<HTMLButtonElement>(
      'button[role="menuitem"]:not(:disabled)',
    );
    items?.[position.last ? items.length - 1 : 0]?.focus({
      preventScroll: true,
    });
    const outside = (event: Event) => {
      const target = event.target;
      if (
        target instanceof Node &&
        !menu.current?.contains(target) &&
        !anchor.current?.contains(target)
      )
        place(undefined);
    };
    const relayout = () => place(undefined);
    document.addEventListener("pointerdown", outside);
    document.addEventListener("focusin", outside);
    window.addEventListener("resize", relayout);
    window.addEventListener("scroll", relayout, true);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("resize", relayout);
      window.removeEventListener("scroll", relayout, true);
    };
  }, [position]);

  return (
    <>
      <button
        type="button"
        ref={anchor}
        data-testid={testId}
        title={label}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={!!position}
        aria-controls={position ? id : undefined}
        disabled={disabled}
        className={
          "clew-plugin-action-trigger" +
          (triggerText ? " clew-plugin-action-trigger-label" : "")
        }
        onClick={() => (position ? close(false) : open())}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
          event.preventDefault();
          open(event.key === "ArrowUp");
        }}
      >
        {triggerText}
        <Icon n={triggerText ? "down" : "more"} size={16} />
      </button>
      {position && (
        <div
          id={id}
          ref={menu}
          role="menu"
          aria-label={label}
          className="clew-plugin-action-menu"
          style={{
            top: position.top,
            left: position.left,
            width: position.width,
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape" || event.key === "Tab") {
              if (event.key === "Escape") event.preventDefault();
              event.stopPropagation();
              close(true);
              return;
            }
            const items = [
              ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
                'button[role="menuitem"]:not(:disabled)',
              ),
            ];
            const index = items.indexOf(
              document.activeElement as HTMLButtonElement,
            );
            const next =
              event.key === "Home"
                ? 0
                : event.key === "End"
                  ? items.length - 1
                  : event.key === "ArrowDown"
                    ? (index + 1) % items.length
                    : event.key === "ArrowUp"
                      ? (index + items.length - 1) % items.length
                      : undefined;
            if (next === undefined) return;
            event.stopPropagation();
            event.preventDefault();
            items[next]?.focus();
          }}
        >
          {actions.map((item) => (
            <div
              className={item.danger ? "clew-plugin-menu-danger" : undefined}
              key={item.label}
              role="none"
            >
              {item.danger && <div role="separator" />}
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                data-testid={item.id}
                disabled={item.disabled}
                onClick={() => {
                  if (!anchor.current) return;
                  close(true);
                  item.run(anchor.current);
                }}
              >
                {item.icon && <Icon n={item.icon} size={15} />}
                <span>{item.label}</span>
              </button>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
