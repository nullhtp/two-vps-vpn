import type { HTMLAttributes } from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const alertVariants = cva("rounded-xl border px-4 py-3 text-sm", {
  variants: {
    variant: {
      default: "bg-muted/60 border-border text-foreground",
      accent: "bg-primary-soft/60 border-primary/30 text-foreground",
      success: "bg-primary-soft/60 border-primary/30 text-foreground",
      warning: "bg-warning/10 border-warning/30 text-foreground",
      destructive: "bg-destructive/10 border-destructive/30 text-foreground",
    },
  },
  defaultVariants: {
    variant: "default",
  },
});

export interface AlertProps
  extends HTMLAttributes<HTMLDivElement>,
    VariantProps<typeof alertVariants> {}

export function Alert({ className, variant, ...props }: AlertProps) {
  return <div role="alert" className={cn(alertVariants({ variant }), className)} {...props} />;
}
