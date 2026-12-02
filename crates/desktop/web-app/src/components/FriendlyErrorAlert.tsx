import { Alert } from "@/components/ui/Alert";
import { Badge } from "@/components/ui/Badge";
import { Disclosure } from "@/components/ui/Disclosure";
import { useApp } from "@/context/AppContext";
import type { FriendlyError } from "@/lib/types";

export function FriendlyErrorAlert({ error }: { error: FriendlyError | null | undefined }) {
  const { tr } = useApp();
  if (!error) return null;

  const title = error.title || error.error || "Error";
  return (
    <Alert variant="destructive" className="flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center gap-2 font-semibold">
        {error.server && <Badge variant="warning">{error.server}</Badge>}
        <span>{title}</span>
      </div>
      {error.message && <div className="text-sm text-foreground-secondary">{error.message}</div>}
      {error.hint && <div className="text-xs text-muted-foreground">{error.hint}</div>}
      {error.details && (
        <Disclosure summary={tr("tech_details")} className="mt-1 bg-background/60">
          <pre className="m-0 whitespace-pre-wrap break-all font-mono text-xs text-muted-foreground">
            {error.details}
          </pre>
        </Disclosure>
      )}
    </Alert>
  );
}
