import { forwardRef, type DialogHTMLAttributes } from "react";

// A persistent work surface retains its DOM, browser guest and PTY while
// moving between split layout and the native modal top layer. Ordinary
// dialogs continue to use the Radix Dialog primitives.
export const PersistentDialogSurface = forwardRef<
  HTMLDialogElement,
  DialogHTMLAttributes<HTMLDialogElement>
>(function PersistentDialogSurface(props, ref) {
  return <dialog {...props} ref={ref} data-ui="persistent-dialog" />;
});
