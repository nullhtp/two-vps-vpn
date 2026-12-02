import { useEffect, useState, type FormEvent } from "react";
import { RefreshCw } from "lucide-react";
import { useLocation } from "wouter";
import { Button } from "@/components/ui/Button";
import { Card, CardContent, CardFooter } from "@/components/ui/Card";
import { OptionCard } from "@/components/ui/OptionCard";
import { SegmentedTabs } from "@/components/ui/SegmentedTabs";
import { useApp } from "@/context/AppContext";
import { Dialog, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/Dialog";
import { Input, Label } from "@/components/ui/Input";
import { FriendlyErrorAlert } from "@/components/FriendlyErrorAlert";
import { apiJson, ApiError } from "@/lib/api";
import type { FriendlyError, Group, ServerAlerts } from "@/lib/types";

const dnsPresets = { default: "1.1.1.1, 8.8.8.8", adguard: "94.140.14.14, 94.140.15.15" };
function presetFor(dns: string): keyof typeof dnsPresets | "custom" {
  return dns === dnsPresets.default ? "default" : dns === dnsPresets.adguard ? "adguard" : "custom";
}

function olderVersion(value: string | null, bundled: string) {
  const release = (v: string) => /^v?(\d+)\.(\d+)\.(\d+)(?:-([^+]+))?(?:\+.*)?$/.exec(v);
  const remote = value && release(value);
  const local = release(bundled);
  if (!remote || !local) return false;
  for (const index of [1, 2, 3]) {
    if (+remote[index] !== +local[index]) return +remote[index] < +local[index];
  }
  return Boolean(remote[4] && !local[4]);
}

function ServerSettings() {
  const { csrfToken, tr, dns, versions, loadState, refreshDevices, refreshBusy, openOperation, toast } = useApp();
  const [preset, setPreset] = useState(presetFor(dns));
  const [custom, setCustom] = useState(dns);
  const [alerts, setAlerts] = useState<ServerAlerts | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [webhook, setWebhook] = useState("");
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState("");
  const [error, setError] = useState<FriendlyError | null>(null);
  const [confirm, setConfirm] = useState<"update" | "rollback" | null>(null);
  useEffect(() => { setPreset(presetFor(dns)); setCustom(dns); }, [dns]);
  function fail(err: unknown) {
    setError(err instanceof ApiError ? err.data : err as FriendlyError);
    setBusy(false); setProgress("");
  }
  async function saveDns(e: FormEvent) {
    e.preventDefault(); setBusy(true); setError(null);
    try {
      await apiJson("POST", "/api/settings/dns", csrfToken, { dns: preset === "custom" ? custom : dnsPresets[preset] });
      await loadState(true);
      toast(tr("saved")); setBusy(false);
    } catch (e) { fail(e); }
  }
  async function readOrSaveAlerts(save: boolean) {
    setBusy(true); setError(null);
    try {
      const { op_id } = await apiJson<{ op_id: string }>(save ? "POST" : "GET", "/api/alerts", csrfToken,
        save ? { enabled, webhook: enabled ? webhook.trim() : null } : undefined);
      openOperation<ServerAlerts>(op_id, {
        onDone: state => {
          setAlerts(state); setEnabled(state.a.enabled || state.b.enabled); setBusy(false);
          if (save) { setWebhook(""); toast(tr("saved")); }
        },
        onError: fail,
      });
    } catch (e) { fail(e); }
  }
  async function runServerAction() {
    if (!confirm) return;
    const action = confirm;
    setConfirm(null); setBusy(true); setError(null); setProgress("");
    try {
      const { op_id } = await apiJson<{ op_id: string }>("POST", `/api/servers/${action}`, csrfToken, { confirmed: true });
      openOperation(op_id, {
        onProgress: p => setProgress(p.label),
        onDone: async () => {
          setBusy(false); setProgress(""); setAlerts(null);
          await loadState(true); toast(tr("server_done"));
          if (action === "update") await refreshDevices();
        },
        onError: fail,
      });
    } catch (e) { fail(e); }
  }
  const outdated = [versions.a, versions.b].some(v => olderVersion(v, versions.bundled));
  return <>
    <hr className="border-0 border-t border-border m-0" />
    <form onSubmit={saveDns} className="flex flex-col items-start gap-2.5">
      <h2 className="text-sm font-semibold">{tr("dns_title")}</h2>
      <p className="text-xs text-muted-foreground">{tr("dns_help")}</p>
      <SegmentedTabs value={preset} onChange={setPreset} items={[
        { value: "default", label: "Cloudflare / Google" }, { value: "adguard", label: "AdGuard DNS" }, { value: "custom", label: tr("dns_custom") },
      ]} />
      {preset === "custom" && <><Label htmlFor="client-dns">{tr("dns_addresses")}</Label>
        <Input id="client-dns" value={custom} required onChange={e => setCustom(e.target.value)} /></>}
      <Button type="submit" size="sm" variant="outline" disabled={busy}>{tr("save")}</Button>
    </form>
    <hr className="border-0 border-t border-border m-0" />
    <section className="flex flex-col items-start gap-2.5">
      <h2 className="text-sm font-semibold">{tr("server_versions")}</h2>
      <span className="text-xs text-muted-foreground">{tr("bundled_version")} · {versions.bundled}</span>
      {(["a","b"] as const).map(role => <div key={role} className="flex gap-2 text-sm">
        <strong>{role.toUpperCase()}</strong>{versions[role] || tr("not_checked")}
        {olderVersion(versions[role], versions.bundled) && <span className="text-primary">{tr("update_available")}</span>}
      </div>)}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" disabled={busy} loading={refreshBusy} onClick={() => void refreshDevices()}>{tr("sync")}</Button>
        {outdated && <Button size="sm" disabled={busy || refreshBusy} onClick={() => setConfirm("update")}>{tr("update_servers")}</Button>}
        <Button size="sm" variant="linkDestructive" disabled={busy || refreshBusy} onClick={() => setConfirm("rollback")}>{tr("stop_servers")}</Button>
      </div>
      {progress && <p role="status" className="text-xs text-muted-foreground">{progress}</p>}
    </section>
    <hr className="border-0 border-t border-border m-0" />
    <form className="flex flex-col items-start gap-2.5" onSubmit={e => { e.preventDefault(); void readOrSaveAlerts(true); }}>
      <h2 className="text-sm font-semibold">{tr("alerts")}</h2>
      {(["a","b"] as const).map(role => <p key={role} className="text-xs text-muted-foreground"><strong>{role.toUpperCase()}</strong>{" · "}
        {alerts ? [tr(alerts[role].enabled ? "alert_on" : "alert_off"), tr("alert_status", { count: alerts[role].failures }),
          tr(alerts[role].incident ? "incident" : "no_incident"), alerts[role].webhook ? "HTTPS" : ""].filter(Boolean).join(" · ") : tr("not_checked")}
      </p>)}
      <Button type="button" size="sm" variant="link" disabled={busy || refreshBusy} onClick={() => void readOrSaveAlerts(false)}>{tr("alerts_check")}</Button>
      <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={enabled} onChange={e => setEnabled(e.target.checked)} />{tr("alerts_enabled")}</label>
      {enabled && <><Label htmlFor="alert-hook">{tr("webhook")}</Label><Input type="url" id="alert-hook" autoComplete="off" required
        pattern="https://.+" placeholder="https://…" value={webhook} onChange={e => setWebhook(e.target.value)} /></>}
      <Button type="submit" size="sm" variant="outline" disabled={busy || refreshBusy}>{tr("save")}</Button>
    </form>
    <FriendlyErrorAlert error={error} />
    {confirm && <Dialog open onClose={() => setConfirm(null)} closeLabel={tr("cancel")}>
      <DialogHeader><DialogTitle>{tr(confirm === "update" ? "update_servers" : "stop_confirm")}</DialogTitle>
        <DialogDescription>{tr(confirm === "update" ? "update_details" : "stop_details")}</DialogDescription></DialogHeader>
      <DialogFooter><Button variant="outline" onClick={() => setConfirm(null)}>{tr("cancel")}</Button>
        <Button variant={confirm === "rollback" ? "destructive" : "default"} onClick={() => void runServerAction()}>{tr("confirm")}</Button></DialogFooter>
    </Dialog>}
  </>;
}

export function SettingsPage() {
  const {
    lang,
    theme,
    group,
    groupCounts, configured,
    hosts,
    appKeyEnrolled,
    healthBusy,
    setLanguage,
    setTheme,
    setGroup,
    runHealthCheck,
    tr,
  } = useApp();
  const [, setLocation] = useLocation();
  const [nextGroup, setNextGroup] = useState<Group | null>(null);

  return (
    <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-5">
          <h1 className="text-xl font-semibold tracking-tight m-0">{tr("settings_title")}</h1>

          <div className="divide-y divide-border">
            <div className="flex flex-wrap items-center justify-between gap-4 py-3.5">
              <span className="text-sm font-medium">{tr("settings_lang_title")}</span>
              <SegmentedTabs
                value={lang}
                onChange={(next) => void setLanguage(next)}
                items={[
                  { value: "ru", label: "Русский" },
                  { value: "en", label: "English" },
                ]}
              />
            </div>

            <div className="flex flex-wrap items-center justify-between gap-4 py-3.5">
              <span className="text-sm font-medium">{tr("settings_theme_title")}</span>
              <SegmentedTabs
                value={theme}
                onChange={setTheme}
                items={[
                  { value: "auto", label: tr("theme_auto") },
                  { value: "light", label: tr("theme_light") },
                  { value: "dark", label: tr("theme_dark") },
                ]}
              />
            </div>
          </div>

          <hr className="border-0 border-t border-border m-0" />

          <div className="flex flex-col gap-2.5">
            <h2 className="text-sm font-semibold m-0">{tr("settings_mode_title")}</h2>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <OptionCard
                name="route_mode"
                value="direct"
                checked={group === "direct"}
                onChange={() => setNextGroup("direct")}
                title={tr("mode_direct_title")}
                description={tr("mode_direct_desc")}
              />
              <OptionCard
                name="route_mode"
                value="original"
                checked={group === "original"}
                onChange={() => setNextGroup("original")}
                title={tr("mode_original_title")}
                description={tr("mode_original_desc")}
              />
            </div>
          </div>

          <hr className="border-0 border-t border-border m-0" />

          <div className="flex flex-col gap-1.5">
            <h2 className="text-sm font-semibold m-0">{tr("settings_servers_title")}</h2>
            {hosts && (
              <div className="font-mono text-xs text-muted-foreground">
                A: {hosts.a_address}
                {hosts.a_port ? `:${hosts.a_port}` : ""} · B: {hosts.b_address}
                {hosts.b_port ? `:${hosts.b_port}` : ""}
              </div>
            )}
            <div className="text-xs text-muted-foreground">
              {appKeyEnrolled ? tr("settings_key_on") : tr("settings_key_off")}
            </div>
          </div>

          {configured && <ServerSettings />}
          <CardFooter>
            <Button variant="outline" size="sm" onClick={() => setLocation("/setup")}>
              {tr("settings_rerun")}
            </Button>
            <Button
              variant="outline"
              size="sm"
              loading={healthBusy}
              onClick={() => void runHealthCheck()}
            >
              {!healthBusy && <RefreshCw className="h-3.5 w-3.5" />}
              <span>{tr("settings_diag_btn")}</span>
            </Button>
          </CardFooter>
        </CardContent>
      </Card>
      {nextGroup && <Dialog open onClose={() => setNextGroup(null)} closeLabel={tr("cancel")}>
        <DialogHeader><DialogTitle>{tr("switch_mode")}</DialogTitle>
          <DialogDescription>{tr("switch_details", groupCounts)}</DialogDescription></DialogHeader>
        <DialogFooter><Button variant="outline" onClick={() => setNextGroup(null)}>{tr("cancel")}</Button>
          <Button onClick={async () => { await setGroup(nextGroup); setNextGroup(null); }}>{tr("confirm")}</Button></DialogFooter>
      </Dialog>}
    </section>
  );
}
