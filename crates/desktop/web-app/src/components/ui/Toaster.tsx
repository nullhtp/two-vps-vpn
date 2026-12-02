import type { ToastMessage } from "@/lib/types";

export function Toaster({ toasts }: { toasts: ToastMessage[] }) {
  if (toasts.length === 0) return null;
  return (
    <div className="fixed bottom-4 right-4 z-50 flex flex-col gap-2 pointer-events-none">
      {toasts.map((item) => (
        <div
          key={item.id}
          className="rounded-xl border border-border bg-foreground text-background px-4 py-2.5 text-sm font-medium shadow-lg animate-view-enter"
        >
          {item.text}
        </div>
      ))}
    </div>
  );
}
