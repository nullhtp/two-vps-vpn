import type { ReactNode } from "react";
import { ChevronDown } from "lucide-react";
import { cn } from "@/lib/utils";

interface DisclosureProps {
  summary: string;
  open?: boolean;
  className?: string;
  children: ReactNode;
}

export function Disclosure({ summary, open, className, children }: DisclosureProps) {
  return (
    <details
      open={open}
      className={cn(
        "group rounded-xl border border-border bg-muted/35 px-3.5 py-2.5 text-sm",
        className,
      )}
    >
      <summary className="flex items-center justify-between gap-2 cursor-pointer list-none font-medium text-muted-foreground hover:text-foreground select-none">
        <span>{summary}</span>
        <ChevronDown className="h-4 w-4 shrink-0 transition-transform duration-150 group-open:rotate-180" />
      </summary>
      <div className="pt-3">{children}</div>
    </details>
  );
}
