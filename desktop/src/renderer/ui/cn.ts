import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

// Keep semantic token groups mergeable so a caller's override really replaces
// the default, rather than relying on Tailwind's generated stylesheet order.
const merge = extendTailwindMerge({
  extend: {
    theme: {
      radius: ["control", "panel", "composer"],
      spacing: ["control-sm", "control-md", "control-lg"],
      shadow: ["float", "dialog"],
    },
    classGroups: {
      z: [
        {
          z: [
            "base",
            "sticky",
            "drawer",
            "dropdown",
            "popover",
            "modal",
            "tooltip",
            "toast",
          ],
        },
      ],
    },
  },
});

/** Compose semantic utilities; caller classes override primitive defaults. */
export function cn(...inputs: ClassValue[]): string {
  return merge(clsx(inputs));
}

export const focusRing =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas";
export const disabledStyle =
  "disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 data-[disabled]:pointer-events-none data-[disabled]:opacity-50";
