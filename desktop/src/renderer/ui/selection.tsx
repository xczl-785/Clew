import * as React from "react";
import * as SelectPrimitive from "@radix-ui/react-select";
import * as TabsPrimitive from "@radix-ui/react-tabs";
import { Check, ChevronDown, ChevronUp } from "lucide-react";
import { cn, focusRing, disabledStyle } from "./cn";
import { OverlayLayerContext, useOverlayLayer } from "./overlay-layer";

export const Select = SelectPrimitive.Root;
export const SelectValue = SelectPrimitive.Value;
export const SelectGroup = SelectPrimitive.Group;
export const SelectTrigger = React.forwardRef<
  React.ComponentRef<typeof SelectPrimitive.Trigger>,
  React.ComponentPropsWithoutRef<typeof SelectPrimitive.Trigger>
>(function SelectTrigger({ className, children, ...props }, ref) {
  return (
    <SelectPrimitive.Trigger
      ref={ref}
      data-ui="select-trigger"
      className={cn(
        "m-0 font-sans inline-flex h-control-md min-w-0 items-center justify-between gap-3 rounded-control border border-solid border-control bg-canvas px-3 py-1.5 text-sm font-normal leading-normal text-primary shadow-none hover:bg-hover data-[placeholder]:text-muted aria-invalid:border-danger",
        focusRing,
        disabledStyle,
        className,
      )}
      {...props}
    >
      {children}
      <SelectPrimitive.Icon asChild>
        <ChevronDown aria-hidden="true" size={16} />
      </SelectPrimitive.Icon>
    </SelectPrimitive.Trigger>
  );
});
export const SelectContent = React.forwardRef<
  React.ComponentRef<typeof SelectPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof SelectPrimitive.Content>
>(function SelectContent(
  { className, children, position = "popper", sideOffset = 5, ...props },
  ref,
) {
  const layer = useOverlayLayer("z-dropdown");
  return (
    <SelectPrimitive.Portal>
      <SelectPrimitive.Content
        ref={ref}
        data-ui="select-content"
        position={position}
        sideOffset={sideOffset}
        className={cn(
          "font-sans z-dropdown max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-control border border-solid border-subtle bg-canvas p-1 text-sm text-primary shadow-float",
          layer,
          className,
        )}
        {...props}
      >
        <SelectPrimitive.ScrollUpButton className="flex justify-center py-1">
          <ChevronUp aria-hidden="true" size={14} />
        </SelectPrimitive.ScrollUpButton>
        <SelectPrimitive.Viewport>
          <OverlayLayerContext.Provider value={layer}>
            {children}
          </OverlayLayerContext.Provider>
        </SelectPrimitive.Viewport>
        <SelectPrimitive.ScrollDownButton className="flex justify-center py-1">
          <ChevronDown aria-hidden="true" size={14} />
        </SelectPrimitive.ScrollDownButton>
      </SelectPrimitive.Content>
    </SelectPrimitive.Portal>
  );
});
export const SelectItem = React.forwardRef<
  React.ComponentRef<typeof SelectPrimitive.Item>,
  React.ComponentPropsWithoutRef<typeof SelectPrimitive.Item>
>(function SelectItem({ className, children, ...props }, ref) {
  return (
    <SelectPrimitive.Item
      ref={ref}
      data-ui="select-item"
      className={cn(
        "relative flex min-h-control-md cursor-default select-none items-center rounded-control py-1.5 pr-8 pl-2 text-sm text-primary outline-none data-[highlighted]:bg-active data-[disabled]:opacity-50",
        className,
      )}
      {...props}
    >
      <SelectPrimitive.ItemText>{children}</SelectPrimitive.ItemText>
      <SelectPrimitive.ItemIndicator className="absolute right-2">
        <Check aria-hidden="true" size={14} />
      </SelectPrimitive.ItemIndicator>
    </SelectPrimitive.Item>
  );
});
export const SelectLabel = React.forwardRef<
  React.ComponentRef<typeof SelectPrimitive.Label>,
  React.ComponentPropsWithoutRef<typeof SelectPrimitive.Label>
>(function SelectLabel({ className, ...props }, ref) {
  return (
    <SelectPrimitive.Label
      ref={ref}
      className={cn("px-2 py-1 text-xs font-medium text-muted", className)}
      {...props}
    />
  );
});
export const Tabs = TabsPrimitive.Root;
export const TabsList = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.List>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.List>
>(function TabsList({ className, ...props }, ref) {
  return (
    <TabsPrimitive.List
      ref={ref}
      data-ui="tabs-list"
      className={cn("inline-flex gap-1 rounded-control bg-rail p-1", className)}
      {...props}
    />
  );
});
export const TabsTrigger = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.Trigger>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.Trigger>
>(function TabsTrigger({ className, ...props }, ref) {
  return (
    <TabsPrimitive.Trigger
      ref={ref}
      data-ui="tabs-trigger"
      className={cn(
        "m-0 font-sans inline-flex h-control-sm items-center justify-center rounded-control border border-solid border-transparent bg-transparent px-3 py-1 text-sm font-medium leading-normal text-muted shadow-none hover:bg-hover data-[state=active]:border-subtle data-[state=active]:bg-canvas data-[state=active]:text-primary",
        focusRing,
        disabledStyle,
        className,
      )}
      {...props}
    />
  );
});
export const TabsContent = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.Content>
>(function TabsContent({ className, ...props }, ref) {
  return (
    <TabsPrimitive.Content
      ref={ref}
      data-ui="tabs-content"
      className={cn("mt-3 text-sm text-primary", focusRing, className)}
      {...props}
    />
  );
});
export type SegmentedControlOption = {
  value: string;
  label: React.ReactNode;
  testId?: string;
  className?: string;
  disabled?: boolean;
};
export type SegmentedControlProps = Omit<
  React.HTMLAttributes<HTMLDivElement>,
  "onChange" | "defaultValue"
> & {
  "aria-label": string;
  options: readonly SegmentedControlOption[];
  value: string;
  onValueChange: (value: string) => void;
  disabled?: boolean;
};
/** A single-choice control, not a tab strip: arrow keys select and rove focus. */
export const SegmentedControl = React.forwardRef<
  HTMLDivElement,
  SegmentedControlProps
>(function SegmentedControl(
  { options, value, onValueChange, disabled, className, onKeyDown, ...props },
  ref,
) {
  return (
    <div
      ref={ref}
      data-ui="segmented-control"
      role="radiogroup"
      aria-disabled={disabled || undefined}
      className={cn(
        "inline-flex flex-wrap gap-1 rounded-control bg-rail p-1",
        className,
      )}
      onKeyDown={(event) => {
        onKeyDown?.(event);
        if (
          event.defaultPrevented ||
          disabled ||
          ![
            "ArrowLeft",
            "ArrowRight",
            "ArrowUp",
            "ArrowDown",
            "Home",
            "End",
          ].includes(event.key)
        )
          return;
        const buttons = Array.from(
          event.currentTarget.querySelectorAll<HTMLButtonElement>(
            '[role="radio"]:not(:disabled)',
          ),
        );
        if (!buttons.length) return;
        const index = buttons.indexOf(event.target as HTMLButtonElement);
        const rtl = getComputedStyle(event.currentTarget).direction === "rtl";
        const previous =
          event.key === "ArrowUp" ||
          event.key === (rtl ? "ArrowRight" : "ArrowLeft");
        const next =
          event.key === "Home"
            ? 0
            : event.key === "End"
              ? buttons.length - 1
              : (index + (previous ? -1 : 1) + buttons.length) % buttons.length;
        event.preventDefault();
        buttons[next].focus();
        buttons[next].click();
      }}
      {...props}
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          data-testid={option.testId}
          aria-checked={value === option.value}
          disabled={disabled || option.disabled}
          tabIndex={
            value === option.value ||
            (!options.some((o) => o.value === value && !o.disabled) &&
              options.find((o) => !o.disabled) === option)
              ? 0
              : -1
          }
          className={cn(
            "m-0 font-sans inline-flex h-control-sm items-center justify-center rounded-control border border-solid border-transparent bg-transparent px-3 py-1 text-sm font-medium leading-normal text-muted shadow-none hover:bg-hover aria-checked:border-subtle aria-checked:bg-canvas aria-checked:text-primary",
            focusRing,
            disabledStyle,
            option.className,
          )}
          onClick={() => onValueChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
});
