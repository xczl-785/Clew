import * as React from "react";
import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import { cn } from "./cn";
import { IconButton } from "./controls";

export type Intent = "neutral" | "positive" | "warn" | "danger";
const intentStyles = {
  neutral: "border-subtle bg-surface text-muted",
  positive: "border-positive/30 bg-positive-tint text-positive",
  warn: "border-warn/30 bg-warn-tint text-warn",
  danger: "border-danger/30 bg-danger-tint text-danger",
};
export type BadgeProps = React.HTMLAttributes<HTMLSpanElement> & {
  intent?: Intent;
};
export const Badge = React.forwardRef<HTMLSpanElement, BadgeProps>(
  function Badge({ intent = "neutral", className, ...props }, ref) {
    return (
      <span
        ref={ref}
        data-ui="badge"
        className={cn(
          "inline-flex items-center gap-1 rounded-full border border-solid px-2 py-0.5 text-xs font-medium leading-normal",
          intentStyles[intent],
          className,
        )}
        {...props}
      />
    );
  },
);
export type TagProps = BadgeProps & {
  onRemove?: () => void;
  removeLabel?: string;
  disabled?: boolean;
};
export const Tag = React.forwardRef<HTMLSpanElement, TagProps>(function Tag(
  {
    onRemove,
    removeLabel = "移除标签",
    disabled,
    children,
    className,
    ...props
  },
  ref,
) {
  return (
    <Badge
      ref={ref}
      data-ui="tag"
      className={cn("rounded-control", disabled && "opacity-50", className)}
      {...props}
    >
      {children}
      {onRemove && (
        <IconButton
          aria-label={removeLabel}
          disabled={disabled}
          onClick={onRemove}
          size="sm"
          className="h-5 w-5"
        >
          <X aria-hidden="true" size={12} />
        </IconButton>
      )}
    </Badge>
  );
});
export const Card = React.forwardRef<
  HTMLDivElement,
  React.HTMLAttributes<HTMLDivElement>
>(function Card({ className, ...props }, ref) {
  return (
    <div
      ref={ref}
      data-ui="card"
      className={cn(
        "rounded-panel border border-solid border-subtle bg-canvas p-4 text-primary",
        className,
      )}
      {...props}
    />
  );
});
export const ListGroup = React.forwardRef<
  HTMLUListElement,
  React.HTMLAttributes<HTMLUListElement>
>(function ListGroup({ className, ...props }, ref) {
  return (
    <ul
      ref={ref}
      data-ui="list-group"
      className={cn(
        "m-0 list-none divide-y divide-subtle overflow-hidden rounded-panel border border-solid border-subtle bg-canvas p-0 text-sm text-primary",
        className,
      )}
      {...props}
    />
  );
});
export const ListGroupItem = React.forwardRef<
  HTMLLIElement,
  React.LiHTMLAttributes<HTMLLIElement>
>(function ListGroupItem({ className, ...props }, ref) {
  return (
    <li
      ref={ref}
      className={cn(
        "flex items-center justify-between gap-3 px-4 py-3",
        className,
      )}
      {...props}
    />
  );
});
export type EmptyStateProps = Omit<
  React.HTMLAttributes<HTMLDivElement>,
  "title"
> & {
  title: React.ReactNode;
  description?: React.ReactNode;
  icon?: React.ReactNode;
  action?: React.ReactNode;
};
export const EmptyState = React.forwardRef<HTMLDivElement, EmptyStateProps>(
  function EmptyState(
    { className, title, description, icon, action, children, ...props },
    ref,
  ) {
    return (
      <div
        ref={ref}
        data-ui="empty-state"
        className={cn(
          "flex flex-col items-center gap-3 rounded-panel border border-dashed border-subtle bg-surface px-6 py-8 text-center text-sm text-muted",
          className,
        )}
        {...props}
      >
        {icon && (
          <span aria-hidden="true" className="text-muted">
            {icon}
          </span>
        )}
        <p className="m-0 text-base font-medium text-primary">{title}</p>
        {description && (
          <p className="m-0 max-w-sm leading-relaxed">{description}</p>
        )}
        {action}
        {children}
      </div>
    );
  },
);
export type BannerProps = React.HTMLAttributes<HTMLDivElement> & {
  intent?: Intent;
};
export const Banner = React.forwardRef<HTMLDivElement, BannerProps>(
  function Banner(
    { intent = "neutral", className, children, role, ...props },
    ref,
  ) {
    const Icon =
      intent === "positive"
        ? CheckCircle2
        : intent === "neutral"
          ? Info
          : AlertCircle;
    return (
      <div
        ref={ref}
        data-ui="banner"
        role={role ?? (intent === "danger" ? "alert" : "status")}
        className={cn(
          "flex items-start gap-2 rounded-control border border-solid p-3 text-sm leading-relaxed",
          intentStyles[intent],
          className,
        )}
        {...props}
      >
        <Icon aria-hidden="true" className="mt-0.5 shrink-0" size={16} />
        <div className="min-w-0 flex-1">{children}</div>
      </div>
    );
  },
);
