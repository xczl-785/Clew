import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";
import * as PopoverPrimitive from "@radix-ui/react-popover";
import * as DropdownPrimitive from "@radix-ui/react-dropdown-menu";
import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import * as CollapsiblePrimitive from "@radix-ui/react-collapsible";
import { Check, ChevronDown, X } from "lucide-react";
import { cn, focusRing, disabledStyle } from "./cn";
import { IconButton } from "./controls";
import { OverlayLayerContext, useOverlayLayer } from "./overlay-layer";

const floatingPanel =
  "font-sans rounded-panel border border-solid border-subtle bg-canvas p-4 text-sm leading-normal text-primary shadow-float outline-none";
export const Dialog = DialogPrimitive.Root;
export const DialogTrigger = DialogPrimitive.Trigger;
export const DialogClose = DialogPrimitive.Close;
export const DialogContent = React.forwardRef<
  React.ComponentRef<typeof DialogPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Content> & {
    closeLabel?: string;
    hideClose?: boolean;
    portalContainer?: HTMLElement;
  }
>(function DialogContent(
  {
    className,
    children,
    closeLabel = "关闭",
    hideClose = false,
    portalContainer,
    ...props
  },
  ref,
) {
  return (
    <DialogPrimitive.Portal container={portalContainer}>
      <DialogPrimitive.Overlay
        data-ui="dialog-overlay"
        className="fixed inset-0 z-modal bg-scrim"
      />
      <DialogPrimitive.Content
        ref={ref}
        data-ui="dialog-content"
        className={cn(
          floatingPanel,
          "fixed top-1/2 left-1/2 z-modal max-h-[calc(100dvh-2rem)] w-[calc(100vw-2rem)] max-w-lg -translate-x-1/2 -translate-y-1/2 overflow-auto p-6 shadow-dialog",
          className,
        )}
        {...props}
      >
        <OverlayLayerContext.Provider value="z-modal">
          {children}
        </OverlayLayerContext.Provider>
        {!hideClose && (
          <DialogPrimitive.Close asChild>
            <IconButton
              aria-label={closeLabel}
              className="absolute top-3 right-3"
            >
              <X aria-hidden="true" size={16} />
            </IconButton>
          </DialogPrimitive.Close>
        )}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  );
});
export const DialogTitle = React.forwardRef<
  React.ComponentRef<typeof DialogPrimitive.Title>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Title>
>(function DialogTitle({ className, ...props }, ref) {
  return (
    <DialogPrimitive.Title
      ref={ref}
      className={cn(
        "m-0 pr-8 text-lg font-semibold leading-normal text-primary",
        className,
      )}
      {...props}
    />
  );
});
export const DialogDescription = React.forwardRef<
  React.ComponentRef<typeof DialogPrimitive.Description>,
  React.ComponentPropsWithoutRef<typeof DialogPrimitive.Description>
>(function DialogDescription({ className, ...props }, ref) {
  return (
    <DialogPrimitive.Description
      ref={ref}
      className={cn("mt-2 mb-4 text-sm leading-relaxed text-muted", className)}
      {...props}
    />
  );
});
export const Popover = PopoverPrimitive.Root;
export const PopoverTrigger = PopoverPrimitive.Trigger;
export const PopoverAnchor = PopoverPrimitive.Anchor;
export const PopoverClose = PopoverPrimitive.Close;
export const PopoverContent = React.forwardRef<
  React.ComponentRef<typeof PopoverPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof PopoverPrimitive.Content>
>(function PopoverContent(
  { className, children, align = "start", sideOffset = 6, ...props },
  ref,
) {
  const layer = useOverlayLayer("z-popover");
  return (
    <PopoverPrimitive.Portal>
      <PopoverPrimitive.Content
        ref={ref}
        data-ui="popover-content"
        align={align}
        sideOffset={sideOffset}
        className={cn(
          floatingPanel,
          "z-popover max-h-[var(--radix-popover-content-available-height)] w-72 max-w-[calc(100vw-2rem)] overflow-auto",
          layer,
          className,
        )}
        {...props}
      >
        <OverlayLayerContext.Provider value={layer}>
          {children}
        </OverlayLayerContext.Provider>
      </PopoverPrimitive.Content>
    </PopoverPrimitive.Portal>
  );
});
export const DropdownMenu = DropdownPrimitive.Root;
export const DropdownMenuTrigger = DropdownPrimitive.Trigger;
export const DropdownMenuGroup = DropdownPrimitive.Group;
export const DropdownMenuContent = React.forwardRef<
  React.ComponentRef<typeof DropdownPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof DropdownPrimitive.Content>
>(function DropdownMenuContent(
  { className, children, sideOffset = 5, ...props },
  ref,
) {
  const layer = useOverlayLayer("z-dropdown");
  return (
    <DropdownPrimitive.Portal>
      <DropdownPrimitive.Content
        ref={ref}
        data-ui="dropdown-content"
        sideOffset={sideOffset}
        className={cn(
          floatingPanel,
          "z-dropdown max-h-[var(--radix-dropdown-menu-content-available-height)] min-w-44 overflow-auto rounded-control p-1",
          layer,
          className,
        )}
        {...props}
      >
        <OverlayLayerContext.Provider value={layer}>
          {children}
        </OverlayLayerContext.Provider>
      </DropdownPrimitive.Content>
    </DropdownPrimitive.Portal>
  );
});
const menuItemStyle = cn(
  "relative flex min-h-control-md cursor-default select-none items-center gap-2 rounded-control px-2 py-1.5 text-sm text-primary outline-none data-[highlighted]:bg-active",
  disabledStyle,
);
export const DropdownMenuItem = React.forwardRef<
  React.ComponentRef<typeof DropdownPrimitive.Item>,
  React.ComponentPropsWithoutRef<typeof DropdownPrimitive.Item> & {
    destructive?: boolean;
  }
>(function DropdownMenuItem({ className, destructive, ...props }, ref) {
  return (
    <DropdownPrimitive.Item
      ref={ref}
      className={cn(
        menuItemStyle,
        destructive && "text-danger data-[highlighted]:bg-danger-tint",
        className,
      )}
      {...props}
    />
  );
});
export const DropdownMenuCheckboxItem = React.forwardRef<
  React.ComponentRef<typeof DropdownPrimitive.CheckboxItem>,
  React.ComponentPropsWithoutRef<typeof DropdownPrimitive.CheckboxItem>
>(function DropdownMenuCheckboxItem({ className, children, ...props }, ref) {
  return (
    <DropdownPrimitive.CheckboxItem
      ref={ref}
      className={cn(menuItemStyle, "pr-8", className)}
      {...props}
    >
      {children}
      <DropdownPrimitive.ItemIndicator className="absolute right-2">
        <Check aria-hidden="true" size={14} />
      </DropdownPrimitive.ItemIndicator>
    </DropdownPrimitive.CheckboxItem>
  );
});
export const DropdownMenuLabel = React.forwardRef<
  React.ComponentRef<typeof DropdownPrimitive.Label>,
  React.ComponentPropsWithoutRef<typeof DropdownPrimitive.Label>
>(function DropdownMenuLabel({ className, ...props }, ref) {
  return (
    <DropdownPrimitive.Label
      ref={ref}
      className={cn("px-2 py-1 text-xs font-medium text-muted", className)}
      {...props}
    />
  );
});
export const DropdownMenuSeparator = React.forwardRef<
  React.ComponentRef<typeof DropdownPrimitive.Separator>,
  React.ComponentPropsWithoutRef<typeof DropdownPrimitive.Separator>
>(function DropdownMenuSeparator({ className, ...props }, ref) {
  return (
    <DropdownPrimitive.Separator
      ref={ref}
      className={cn("my-1 h-px bg-subtle", className)}
      {...props}
    />
  );
});
export const TooltipProvider = TooltipPrimitive.Provider;
export const Tooltip = TooltipPrimitive.Root;
export const TooltipTrigger = TooltipPrimitive.Trigger;
export const TooltipContent = React.forwardRef<
  React.ComponentRef<typeof TooltipPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof TooltipPrimitive.Content>
>(function TooltipContent({ className, sideOffset = 6, ...props }, ref) {
  return (
    <TooltipPrimitive.Portal>
      <TooltipPrimitive.Content
        ref={ref}
        data-ui="tooltip-content"
        sideOffset={sideOffset}
        className={cn(
          "font-sans z-tooltip max-w-64 rounded-control border border-solid border-subtle bg-action px-2.5 py-1.5 text-xs leading-normal text-action-foreground shadow-float",
          className,
        )}
        {...props}
      />
    </TooltipPrimitive.Portal>
  );
});
export const Disclosure = CollapsiblePrimitive.Root;
export const DisclosureTrigger = React.forwardRef<
  React.ComponentRef<typeof CollapsiblePrimitive.Trigger>,
  React.ComponentPropsWithoutRef<typeof CollapsiblePrimitive.Trigger>
>(function DisclosureTrigger({ className, children, asChild, ...props }, ref) {
  // asChild leaves composition (including its disclosure icon) with the caller.
  return (
    <CollapsiblePrimitive.Trigger
      ref={ref}
      data-ui="disclosure-trigger"
      asChild={asChild}
      className={cn(
        "group m-0 font-sans flex min-h-control-md w-full items-center justify-between gap-2 rounded-control border border-solid border-transparent bg-transparent px-2 py-1.5 text-left text-sm font-medium leading-normal text-primary shadow-none hover:bg-hover",
        focusRing,
        disabledStyle,
        className,
      )}
      {...props}
    >
      {asChild ? (
        children
      ) : (
        <>
          {children}
          <ChevronDown
            aria-hidden="true"
            size={16}
            className="transition-transform group-data-[state=open]:rotate-180"
          />
        </>
      )}
    </CollapsiblePrimitive.Trigger>
  );
});
export const DisclosureContent = React.forwardRef<
  React.ComponentRef<typeof CollapsiblePrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof CollapsiblePrimitive.Content>
>(function DisclosureContent({ className, ...props }, ref) {
  return (
    <CollapsiblePrimitive.Content
      ref={ref}
      data-ui="disclosure-content"
      className={cn("px-2 py-3 text-sm leading-relaxed text-muted", className)}
      {...props}
    />
  );
});
