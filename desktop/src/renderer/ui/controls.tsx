import * as React from "react";
import * as SwitchPrimitive from "@radix-ui/react-switch";
import * as CheckboxPrimitive from "@radix-ui/react-checkbox";
import { Check, Minus } from "lucide-react";
import { cn, disabledStyle, focusRing } from "./cn";

export type ButtonProps = React.ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "ghost" | "danger";
  size?: "sm" | "md" | "lg";
};
const buttonVariants = {
  primary:
    "border-transparent bg-action text-action-foreground hover:bg-action/90",
  secondary: "border-control bg-canvas text-primary hover:bg-hover",
  ghost: "border-transparent bg-transparent text-primary hover:bg-hover",
  danger: "border-danger bg-danger-tint text-danger hover:bg-danger-tint/80",
};
const buttonSizes = {
  sm: "h-control-sm px-2 text-xs",
  md: "h-control-md px-3 text-sm",
  lg: "h-control-lg px-4 text-base",
};
export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  function Button(
    {
      className,
      variant = "secondary",
      size = "md",
      type = "button",
      ...props
    },
    ref,
  ) {
    return (
      <button
        ref={ref}
        data-ui="button"
        type={type}
        className={cn(
          "m-0 font-sans inline-flex shrink-0 cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-control border border-solid py-0 font-medium leading-normal shadow-none transition-colors",
          focusRing,
          disabledStyle,
          buttonVariants[variant],
          buttonSizes[size],
          className,
        )}
        {...props}
      />
    );
  },
);
export type IconButtonProps = ButtonProps & { "aria-label": string };
export const IconButton = React.forwardRef<HTMLButtonElement, IconButtonProps>(
  function IconButton(
    { size = "md", variant = "ghost", className, ...props },
    ref,
  ) {
    return (
      <Button
        ref={ref}
        size={size}
        variant={variant}
        className={cn(
          "p-0",
          size === "sm"
            ? "w-control-sm"
            : size === "lg"
              ? "w-control-lg"
              : "w-control-md",
          className,
        )}
        {...props}
      />
    );
  },
);
const inputStyle = cn(
  "m-0 font-sans w-full min-w-0 rounded-control border border-solid border-control bg-canvas px-3 py-1.5 text-sm font-normal leading-normal text-primary shadow-none placeholder:text-muted aria-invalid:border-danger aria-invalid:focus-visible:ring-danger",
  focusRing,
  disabledStyle,
);
// Choice controls have dedicated Radix primitives, not browser-native appearance.
export type InputProps = Omit<
  React.InputHTMLAttributes<HTMLInputElement>,
  "type"
> & {
  type?:
    | "text"
    | "search"
    | "email"
    | "password"
    | "tel"
    | "url"
    | "number"
    | "date"
    | "datetime-local"
    | "month"
    | "week"
    | "time"
    | "file"
    | "hidden";
};
export const Input = React.forwardRef<HTMLInputElement, InputProps>(
  function Input({ className, type = "text", ...props }, ref) {
    return (
      <input
        ref={ref}
        data-ui="input"
        type={type}
        className={cn(inputStyle, "h-control-md", className)}
        {...props}
      />
    );
  },
);
export const Textarea = React.forwardRef<
  HTMLTextAreaElement,
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
>(function Textarea({ className, rows = 3, ...props }, ref) {
  return (
    <textarea
      ref={ref}
      data-ui="textarea"
      rows={rows}
      className={cn(inputStyle, "resize-y", className)}
      {...props}
    />
  );
});
export const Switch = React.forwardRef<
  React.ComponentRef<typeof SwitchPrimitive.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitive.Root>
>(function Switch({ className, ...props }, ref) {
  return (
    <SwitchPrimitive.Root
      ref={ref}
      data-ui="switch"
      className={cn(
        "m-0 font-sans inline-flex h-6 w-10 shrink-0 cursor-pointer items-center rounded-full border border-solid border-control bg-active p-0.5 shadow-none data-[state=checked]:border-action data-[state=checked]:bg-action aria-invalid:border-danger",
        focusRing,
        disabledStyle,
        className,
      )}
      {...props}
    >
      <SwitchPrimitive.Thumb className="pointer-events-none block size-4 rounded-full bg-canvas transition-transform data-[state=checked]:translate-x-4 data-[state=checked]:bg-action-foreground rtl:data-[state=checked]:-translate-x-4" />
    </SwitchPrimitive.Root>
  );
});
export const Checkbox = React.forwardRef<
  React.ComponentRef<typeof CheckboxPrimitive.Root>,
  React.ComponentPropsWithoutRef<typeof CheckboxPrimitive.Root>
>(function Checkbox({ className, checked, defaultChecked, ...props }, ref) {
  return (
    <CheckboxPrimitive.Root
      ref={ref}
      data-ui="checkbox"
      checked={checked}
      defaultChecked={defaultChecked}
      className={cn(
        "group m-0 font-sans inline-flex size-4 shrink-0 cursor-pointer items-center justify-center rounded-sm border border-solid border-control bg-canvas p-0 text-primary shadow-none data-[state=checked]:border-action data-[state=checked]:bg-action data-[state=checked]:text-action-foreground data-[state=indeterminate]:bg-action data-[state=indeterminate]:text-action-foreground aria-invalid:border-danger",
        focusRing,
        disabledStyle,
        className,
      )}
      {...props}
    >
      <CheckboxPrimitive.Indicator className="flex items-center justify-center">
        <Check
          aria-hidden="true"
          size={12}
          className="group-data-[state=indeterminate]:hidden"
        />
        <Minus
          aria-hidden="true"
          size={12}
          className="hidden group-data-[state=indeterminate]:block"
        />
      </CheckboxPrimitive.Indicator>
    </CheckboxPrimitive.Root>
  );
});
