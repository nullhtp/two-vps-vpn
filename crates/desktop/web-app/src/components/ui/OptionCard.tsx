import { cn } from "@/lib/utils";

interface OptionCardProps {
  name: string;
  value: string;
  checked: boolean;
  onChange: () => void;
  title: string;
  description: string;
}

export function OptionCard({
  name,
  value,
  checked,
  onChange,
  title,
  description,
}: OptionCardProps) {
  return (
    <label
      className={cn(
        "flex items-start gap-3 rounded-xl border p-3.5 cursor-pointer transition-all",
        checked
          ? "border-primary bg-primary-soft/50 ring-1 ring-primary/30"
          : "border-border bg-muted/40 hover:border-border-strong",
      )}
    >
      <input
        type="radio"
        name={name}
        value={value}
        checked={checked}
        onChange={onChange}
        className="sr-only"
      />
      <span
        aria-hidden="true"
        className={cn(
          "mt-0.5 flex h-4.5 w-4.5 shrink-0 items-center justify-center rounded-full border-2 transition-colors",
          checked ? "border-primary" : "border-border-strong",
        )}
      >
        {checked && <span className="h-2 w-2 rounded-full bg-primary" />}
      </span>
      <span className="flex flex-col gap-0.5">
        <span className="text-sm font-semibold text-foreground">{title}</span>
        <span className="text-xs text-muted-foreground leading-relaxed">{description}</span>
      </span>
    </label>
  );
}
