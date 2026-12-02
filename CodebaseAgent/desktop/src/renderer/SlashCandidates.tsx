import { composerCopy } from "./composer-copy";
import { useEffect, useState, type RefObject } from "react";
import "./slash-candidates.css";
import { localCommand } from "./local-commands";
export function SlashCandidates({
  commands,
  inputRef,
  onPick,
  onDismiss,
}: {
  commands: { name: string; label: string }[];
  inputRef: RefObject<HTMLTextAreaElement | null>;
  onPick: (name: string) => void;
  onDismiss: () => void;
}) {
  const [active, setActive] = useState(0);
  useEffect(() => setActive(0), [commands.map((c) => c.name).join("|")]);
  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    const key = (event: KeyboardEvent) => {
      if (event.isComposing || event.ctrlKey || event.metaKey || event.altKey)
        return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopImmediatePropagation();
        onDismiss();
        return;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        event.stopImmediatePropagation();
        setActive(
          (n) =>
            (n + (event.key === "ArrowDown" ? 1 : -1) + commands.length) %
            commands.length,
        );
      } else if (
        (event.key === "Tab" ||
          (event.key === "Enter" &&
            localCommand(input.value).kind !== "command")) &&
        !event.shiftKey
      ) {
        event.preventDefault();
        event.stopImmediatePropagation();
        onPick(commands[Math.min(active, commands.length - 1)].name);
      }
    };
    input.addEventListener("keydown", key, true);
    return () => input.removeEventListener("keydown", key, true);
  }, [commands, active, inputRef, onPick, onDismiss]);
  return (
    <div
      className="slash-candidates"
      role="listbox"
      aria-label={composerCopy("本地命令")}
    >
      {commands.map((c, i) => (
        <button
          type="button"
          role="option"
          aria-selected={i === active}
          key={c.name}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => onPick(c.name)}
        >
          <strong>{c.name}</strong>
          <span>{composerCopy(c.label)}</span>
        </button>
      ))}
    </div>
  );
}
