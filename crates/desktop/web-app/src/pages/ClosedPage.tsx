import { Card, CardContent } from "@/components/ui/Card";
import { useApp } from "@/context/AppContext";

export function ClosedPage() {
  const { tr } = useApp();
  return (
    <section className="mx-auto max-w-md px-4 py-20 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-2 text-center py-10">
          <h1 className="text-lg font-semibold m-0">{tr("session_closed_title")}</h1>
          <p className="text-sm text-muted-foreground m-0">{tr("session_closed_body")}</p>
        </CardContent>
      </Card>
    </section>
  );
}
