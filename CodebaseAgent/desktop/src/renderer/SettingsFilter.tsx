import { type RefObject, useRef } from "react";
import { Icon } from "./parts";

/** A local presentation filter: no shortcut registration or backend query. */
export function SettingsFilter({
  id,
  label,
  placeholder,
  value,
  onChange,
  describedBy,
  inputRef,
}: {
  id: string;
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  describedBy?: string;
  inputRef?: RefObject<HTMLInputElement | null>;
}) {
  const localInput = useRef<HTMLInputElement>(null);
  const input = inputRef ?? localInput;
  const composing = useRef(false);
  return (
    <div className="cba-settings-filter">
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
      {value && (
        <button
          type="button"
          data-testid={id.replace(/-search$/, "-clear")}
          aria-label={"清除" + label}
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
