import { createContext, useContext } from "react";

// Portals retain React context: nested panels share their parent's layer and
// paint after it, so a Select inside a Popover or Dialog cannot fall behind it.
type OverlayLayer = "z-dropdown" | "z-popover" | "z-modal";
export const OverlayLayerContext = createContext<OverlayLayer | undefined>(
  undefined,
);
export const useOverlayLayer = (fallback: OverlayLayer) =>
  useContext(OverlayLayerContext) ?? fallback;
