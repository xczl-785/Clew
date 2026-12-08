import { tr } from "./i18n";
import { type RefObject, useRef } from "react";
import { Icon } from "./parts";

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
    <div className="cba-settings-filter" data-disabled={disabled || undefined}>
      <label htmlFor={id} className="cba-settings-sr">
        {label}
      </label>
      <span className="cba-settings-filter-icon" aria-hidden="true">
        <Icon n="search" size={15} />
      </span>
      <input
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
        <button
          type="button"
          data-testid={id.replace(/-search$/, "-clear")}
          aria-label={tr("清除") + label}
          onClick={() => {
            onChange("");
            input.current?.focus();
          }}
        >
          <Icon n="close" size={14} />
        </button>
      )}
    </div>
  );
}
