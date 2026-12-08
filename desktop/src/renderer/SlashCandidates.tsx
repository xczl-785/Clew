import { composerCopy } from "./composer-copy";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { ComposerCandidatePopup } from "./ComposerCandidatePopup";
import { localCommand } from "./local-commands";
export function SlashCandidates({
  commands,
  inputRef,
  composing,
  onPick,
  onDismiss,
}: {
  commands: { name: string; label: string }[];
  inputRef: RefObject<HTMLTextAreaElement | null>;
  composing: RefObject<boolean>;
  onPick: (name: string) => void;
  onDismiss: () => void;
}) {
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    list.current?.children[active]?.scrollIntoView({ block: "nearest" });
  }, [active]);
  useEffect(() => setActive(0), [commands.map((c) => c.name).join("|")]);
  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    const key = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        composing.current ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey
      )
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
  }, [commands, active, inputRef, composing, onPick, onDismiss]);
  return (
    <ComposerCandidatePopup inputRef={inputRef} test="slash-candidates">
      <ul ref={list} role="listbox" aria-label={composerCopy("本地命令")}>
        {commands.map((c, i) => (
          <li
            role="option"
            aria-selected={i === active}
            key={c.name}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              if (!composing.current) onPick(c.name);
            }}
          >
            <span className="ext-candidate-path">
              <strong>{c.name}</strong>
              <small>{composerCopy(c.label)}</small>
            </span>
          </li>
        ))}
      </ul>
    </ComposerCandidatePopup>
  );
}
