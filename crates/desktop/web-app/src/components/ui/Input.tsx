import {
  forwardRef,
  type InputHTMLAttributes,
  type LabelHTMLAttributes,
  type TextareaHTMLAttributes,
  useState,
} from "react";
import { Eye, EyeOff, X } from "lucide-react";
import { cn } from "@/lib/utils";

const baseInputClass =
  "flex w-full rounded-lg border border-border bg-background px-3 py-2 text-sm text-foreground placeholder:text-muted-foreground transition-colors focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-primary disabled:cursor-not-allowed disabled:opacity-50";

export function Label({ className, ...props }: LabelHTMLAttributes<HTMLLabelElement>) {
  return (
    <label
      className={cn("text-xs font-medium text-foreground-secondary select-none", className)}
      {...props}
    />
  );
}

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  error?: boolean;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(
  ({ className, error, ...props }, ref) => (
    <input
      ref={ref}
      className={cn(
        baseInputClass,
        "h-10",
        error && "border-destructive focus-visible:outline-destructive",
        className,
      )}
      {...props}
    />
  ),
);
Input.displayName = "Input";

export interface PasswordInputProps extends Omit<InputProps, "type"> {
  toggleLabel?: string;
}

export const PasswordInput = forwardRef<HTMLInputElement, PasswordInputProps>(
  ({ className, toggleLabel = "Toggle visibility", error, ...props }, ref) => {
    const [visible, setVisible] = useState(false);
    return (
      <div className="relative flex items-center w-full">
        <Input
          ref={ref}
          type={visible ? "text" : "password"}
          error={error}
          className={cn("pr-10", className)}
          {...props}
        />
        <button
          type="button"
          onClick={() => setVisible((v) => !v)}
          aria-label={toggleLabel}
          title={toggleLabel}
          className="absolute right-1.5 inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted/70 cursor-pointer transition-colors"
        >
          {visible ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
        </button>
      </div>
    );
  },
);
PasswordInput.displayName = "PasswordInput";

export interface ClearableInputProps extends InputProps {
  onClear?: () => void;
  clearLabel?: string;
}

export const ClearableInput = forwardRef<HTMLInputElement, ClearableInputProps>(
  ({ className, value, onClear, clearLabel = "Clear", error, ...props }, ref) => {
    const hasValue = typeof value === "string" ? value.length > 0 : Boolean(value);
    return (
      <div className="relative flex items-center w-full">
        <Input
          ref={ref}
          value={value}
          error={error}
          className={cn(hasValue && "pr-10", className)}
          {...props}
        />
        {hasValue && onClear && (
          <button
            type="button"
            onClick={onClear}
            aria-label={clearLabel}
            title={clearLabel}
            className="absolute right-1.5 inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted/70 cursor-pointer transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        )}
      </div>
    );
  },
);
ClearableInput.displayName = "ClearableInput";

export const Textarea = forwardRef<
  HTMLTextAreaElement,
  TextareaHTMLAttributes<HTMLTextAreaElement>
>(({ className, ...props }, ref) => (
  <textarea ref={ref} className={cn(baseInputClass, "min-h-20 resize-y", className)} {...props} />
));
Textarea.displayName = "Textarea";
