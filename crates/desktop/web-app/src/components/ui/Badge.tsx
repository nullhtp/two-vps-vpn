import type { HTMLAttributes } from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium whitespace-nowrap border",
  {
    variants: {
      variant: {
        default: "bg-muted text-foreground-secondary border-border",
        accent: "bg-primary-soft text-primary border-primary/25",
        success: "bg-primary-soft text-primary border-primary/25",
        warning: "bg-warning/10 text-warning border-warning/25",
        destructive: "bg-destructive/10 text-destructive border-destructive/25",
        outline: "bg-transparent text-muted-foreground border-border",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface BadgeProps
  extends HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, variant, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ variant }), className)} {...props} />;
}
