import { type FormEvent, useState } from "react";
import { ArrowRight, Search } from "lucide-react";
import { FriendlyErrorAlert } from "@/components/FriendlyErrorAlert";
import { Alert } from "@/components/ui/Alert";
import { Button } from "@/components/ui/Button";
import { Card, CardContent } from "@/components/ui/Card";
import { Disclosure } from "@/components/ui/Disclosure";
import { ClearableInput } from "@/components/ui/Input";
import { useApp } from "@/context/AppContext";
import { apiJson, type ApiError } from "@/lib/api";
import type { FriendlyError, RouteResult } from "@/lib/types";

const EXAMPLE_DOMAINS = ["gosuslugi.ru", "youtube.com", "wikipedia.org"];

export function RoutePage() {
  const { csrfToken, tr, openOperation } = useApp();
  const [domain, setDomain] = useState("");
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<RouteResult | null>(null);
  const [error, setError] = useState<FriendlyError | null>(null);

  const checkDomain = async (target: string) => {
    setLoading(true);
    setError(null);
    setResult(null);
    try {
      const res = await apiJson<{ op_id: string }>("POST", "/api/route/check", csrfToken, {
        destination: target,
      });
      openOperation<RouteResult>(res.op_id, {
        onDone: (data) => {
          setLoading(false);
          setResult(data);
        },
        onError: (err) => {
          setLoading(false);
          setError(err);
        },
      });
    } catch (err) {
      setLoading(false);
      setError((err as ApiError)?.data || { title: "Error" });
    }
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    void checkDomain(domain);
  };

  const rowsText = (result?.rows || []).map((r) => `${r.ip} -> ${r.exit || "?"}`).join("\n");

  return (
    <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-5">
          <div>
            <h1 className="text-xl font-semibold tracking-tight m-0">{tr("route_title")}</h1>
            <p className="text-sm text-muted-foreground mt-1 m-0">{tr("route_sub")}</p>
          </div>

          <form onSubmit={handleSubmit} className="flex flex-wrap items-center gap-2.5">
            <div className="flex-1 min-w-52">
              <ClearableInput
                value={domain}
                onChange={(e) => setDomain(e.target.value)}
                onClear={() => {
                  setDomain("");
                  setResult(null);
                  setError(null);
                }}
                clearLabel={tr("clear_input")}
                placeholder={tr("route_input_ph")}
              />
            </div>
            <Button type="submit" variant="default" loading={loading}>
              {!loading && <Search className="h-4 w-4" />}
              <span>{tr("route_btn")}</span>
            </Button>
          </form>

          <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span>{tr("route_examples")}</span>
            {EXAMPLE_DOMAINS.map((ex) => (
              <button
                key={ex}
                type="button"
                onClick={() => {
                  setDomain(ex);
                  void checkDomain(ex);
                }}
                className="rounded-full border border-border bg-muted/50 px-3 py-1 text-xs font-medium text-foreground-secondary hover:border-primary hover:text-primary transition-colors cursor-pointer"
              >
                {ex}
              </button>
            ))}
          </div>

          <FriendlyErrorAlert error={error} />

          {result && (
            <div className="flex flex-col gap-3">
              <Alert variant="success" className="flex flex-col gap-2">
                <strong className="text-sm">{result.destination}</strong>
                <div className="text-sm text-foreground-secondary">{result.summary}</div>
                {(result.exit_kind === "russia" || result.exit_kind === "abroad") && (
                  <div className="flex flex-wrap items-center gap-1.5 text-xs font-medium text-foreground pt-1">
                    <span className="rounded-md bg-card px-2 py-0.5 border border-border">
                      {tr("nav_devices")}
                    </span>
                    <ArrowRight className="h-3.5 w-3.5 text-muted-foreground" />
                    <span className="rounded-md bg-card px-2 py-0.5 border border-border">
                      {tr("server_a_title")}
                    </span>
                    {result.exit_kind === "abroad" && (
                      <>
                        <ArrowRight className="h-3.5 w-3.5 text-muted-foreground" />
                        <span className="rounded-md bg-card px-2 py-0.5 border border-border">
                          {tr("server_b_title")}
                        </span>
                      </>
                    )}
                    <ArrowRight className="h-3.5 w-3.5 text-muted-foreground" />
                    <span className="rounded-md bg-card px-2 py-0.5 border border-border font-mono">
                      {result.destination}
                    </span>
                  </div>
                )}
              </Alert>

              {rowsText && (
                <Disclosure summary={tr("tech_details")}>
                  <pre className="m-0 whitespace-pre-wrap font-mono text-xs text-muted-foreground">
                    {rowsText}
                  </pre>
                </Disclosure>
              )}
            </div>
          )}
        </CardContent>
      </Card>
    </section>
  );
}
