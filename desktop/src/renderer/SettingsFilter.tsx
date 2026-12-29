import { tr } from "./i18n";
import { type RefObject, useRef } from "react";
import { Search, X } from "lucide-react";
import { Input, IconButton } from "./ui";

/** Shared search input; the caller owns how and where results are queried. */
export function SettingsFilter({
  id,
  label,
  placeholder,
  value,
  maxLength,
  disabled = false,
  onChange,
  describedBy,
  inputRef,
}: {
  id: string;
  label: string;
  placeholder: string;
  value: string;
  maxLength?: number;
  disabled?: boolean;
  onChange: (value: string) => void;
  describedBy?: string;
  inputRef?: RefObject<HTMLInputElement | null>;
}) {
  const localInput = useRef<HTMLInputElement>(null);
  const input = inputRef ?? localInput;
  const composing = useRef(false);
  return (
    <div
      className="cba-settings-filter grid min-h-[34px] w-full min-w-0 grid-cols-[auto_minmax(0,1fr)_24px] items-center gap-1.5 rounded-control border border-solid border-subtle bg-surface pt-0.5 pr-1.5 pb-0.5 pl-2.5 text-muted data-[disabled=true]:bg-transparent focus-within:border-accent"
      data-disabled={disabled || undefined}
    >
      <label htmlFor={id} className="cba-settings-sr sr-only">
        {label}
      </label>
      <span className="cba-settings-filter-icon grid" aria-hidden="true">
        <Search size={15} aria-hidden="true" />
      </span>
      <Input
        className="h-auto min-w-0 w-full border-0 bg-transparent px-0.5 py-1 text-sm focus-visible:ring-0 focus-visible:ring-offset-0"
        id={id}
        ref={input}
        data-testid={id}
        type="text"
        aria-describedby={describedBy}
        placeholder={placeholder}
        value={value}
        maxLength={maxLength}
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onChange(event.currentTarget.value)}
        onBlur={() => {
          composing.current = false;
        }}
        onCompositionStart={() => {
          composing.current = true;
        }}
        onCompositionEnd={() => {
          composing.current = false;
        }}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          if (
            composing.current ||
            event.nativeEvent.isComposing ||
            event.nativeEvent.keyCode === 229
          ) {
            // Let the IME handle Escape without closing the settings route.
            event.stopPropagation();
          } else if (value) {
            event.preventDefault();
            event.stopPropagation();
            onChange("");
          }
        }}
      />
      {value && !disabled && (
        <IconButton
          className="size-6 rounded-sm hover:bg-active"
          type="button"
          data-testid={id.replace(/-search$/, "-clear")}
          aria-label={tr("清除") + label}
          onClick={() => {
            onChange("");
            input.current?.focus();
          }}
        >
          <X size={14} aria-hidden="true" />
        </IconButton>
      )}
    </div>
  );
}
