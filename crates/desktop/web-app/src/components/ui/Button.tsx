import { type ButtonHTMLAttributes, forwardRef } from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";

export const buttonVariants = cva(
  "inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-lg text-sm font-medium transition-colors cursor-pointer disabled:pointer-events-none disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-primary",
  {
    variants: {
      variant: {
        default: "bg-primary text-primary-foreground shadow-xs hover:opacity-92",
        secondary: "bg-muted text-foreground border border-border hover:bg-muted/80",
        outline:
          "border border-border bg-card text-foreground hover:border-border-strong hover:bg-muted/50",
        ghost: "text-muted-foreground hover:text-foreground hover:bg-muted/70",
        destructive: "bg-destructive text-white shadow-xs hover:opacity-92",
        link: "text-primary hover:underline underline-offset-4 h-auto px-1 py-0.5 font-medium",
        linkDestructive:
          "text-destructive hover:underline underline-offset-4 h-auto px-1 py-0.5 font-medium",
      },
      size: {
        default: "h-10 px-4 py-2",
        sm: "h-8.5 px-3 text-xs rounded-md",
        icon: "h-8.5 w-8.5 rounded-md",
      },
    },
    defaultVariants: {
      variant: "outline",
      size: "default",
    },
  },
);

export interface ButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  loading?: boolean;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, loading, disabled, children, type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      disabled={disabled || loading}
      className={cn(buttonVariants({ variant, size }), className)}
      {...props}
    >
      {loading && <Loader2 className="h-4 w-4 animate-spin shrink-0" aria-hidden="true" />}
      {children}
    </button>
  ),
);
Button.displayName = "Button";
