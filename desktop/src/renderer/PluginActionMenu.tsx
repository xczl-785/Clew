import { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  Ellipsis,
  File,
  FolderOpen,
  Plus,
  Settings,
  Square,
  Trash2,
} from "lucide-react";
import {
  Button,
  IconButton,
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "./ui";

const icons = {
  "folder-open": FolderOpen,
  plus: Plus,
  file: File,
  stop: Square,
  check: Check,
  settings: Settings,
  trash: Trash2,
};
type Action = {
  id?: string;
  label: string;
  icon?: keyof typeof icons;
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
  const focusLast = useRef(false);
  const selected = useRef(false);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!open) return;
    const focusFrame = requestAnimationFrame(() => {
      const items = menu.current?.querySelectorAll<HTMLElement>(
        '[role="menuitem"]:not([data-disabled])',
      );
      // Radix already enters the first item for ArrowDown. Do not reset
      // a keyboard selection that advanced before the pointer-entry frame.
      if (
        items?.length &&
        (focusLast.current ||
          !Array.from(items).includes(document.activeElement as HTMLElement))
      )
        items[focusLast.current ? items.length - 1 : 0]?.focus({
          preventScroll: true,
        });
    });
    const relayout = () => setOpen(false);
    window.addEventListener("resize", relayout);
    window.addEventListener("scroll", relayout, true);
    return () => {
      cancelAnimationFrame(focusFrame);
      window.removeEventListener("resize", relayout);
      window.removeEventListener("scroll", relayout, true);
    };
  }, [open]);
  const triggerProps = {
    ref: anchor,
    "data-testid": testId,
    title: label,
    "aria-label": label,
    disabled,
    onKeyDown: (event: React.KeyboardEvent<HTMLButtonElement>) => {
      if (event.key === "ArrowUp" && !open && !disabled) {
        event.preventDefault();
        focusLast.current = true;
        selected.current = false;
        setOpen(true);
      }
    },
  };
  return (
    <DropdownMenu
      modal={false}
      open={open}
      onOpenChange={(value) => {
        if (value) {
          focusLast.current = false;
          selected.current = false;
        }
        setOpen(value);
      }}
    >
      <DropdownMenuTrigger asChild>
        {triggerText ? (
          <Button
            variant="ghost"
            className="clew-plugin-action-trigger clew-plugin-action-trigger-label gap-1 px-2 text-muted aria-expanded:bg-active aria-expanded:text-primary"
            {...triggerProps}
          >
            {triggerText}
            <ChevronDown size={16} />
          </Button>
        ) : (
          <IconButton
            className="clew-plugin-action-trigger max-[800px]:size-control-sm text-muted aria-expanded:bg-active aria-expanded:text-primary"
            {...triggerProps}
          >
            <Ellipsis size={16} />
          </IconButton>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent
        ref={menu}
        aria-label={label}
        className={
          "clew-plugin-action-menu min-w-0 rounded-panel bg-raised " +
          (triggerText ? "w-[154px]" : "w-[140px]")
        }
        align="end"
        collisionPadding={8}
        loop
        onCloseAutoFocus={(event) => {
          if (selected.current) event.preventDefault();
        }}
        onKeyDown={(event) => {
          if (event.key === "Tab") {
            event.preventDefault();
            event.stopPropagation();
            setOpen(false);
          }
        }}
      >
        {actions.map((item) => {
          const ActionIcon = item.icon ? icons[item.icon] : undefined;
          return (
            <div
              key={item.label}
              role="none"
              className={item.danger ? "clew-plugin-menu-danger" : undefined}
            >
              {item.danger && <DropdownMenuSeparator />}
              <DropdownMenuItem
                destructive={item.danger}
                disabled={item.disabled}
                data-testid={item.id}
                onSelect={() => {
                  const origin = anchor.current;
                  if (!origin) return;
                  selected.current = true;
                  origin.focus({ preventScroll: true });
                  item.run(origin);
                }}
              >
                {ActionIcon && <ActionIcon size={15} />}
                <span>{item.label}</span>
              </DropdownMenuItem>
            </div>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
