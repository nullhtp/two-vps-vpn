import { type DragEvent, type FormEvent, useState } from "react";
import { Check, Download, Upload } from "lucide-react";
import { useLocation } from "wouter";
import { FriendlyErrorAlert } from "@/components/FriendlyErrorAlert";
import { Alert } from "@/components/ui/Alert";
import { Button } from "@/components/ui/Button";
import { Card, CardContent, CardFooter } from "@/components/ui/Card";
import { Disclosure } from "@/components/ui/Disclosure";
import { Input, Label, PasswordInput } from "@/components/ui/Input";
import { SegmentedTabs } from "@/components/ui/SegmentedTabs";
import { useApp } from "@/context/AppContext";
import { apiFetch, apiJson, type ApiError } from "@/lib/api";
import type { BackupPair, FriendlyError } from "@/lib/types";
import { cn } from "@/lib/utils";

export function BackupPage() {
  const { configured, csrfToken, loadState, tr } = useApp();
  const [, setLocation] = useLocation();

  const [tab, setTab] = useState<"export" | "restore">(() => (configured ? "export" : "restore"));
  const activeTab = configured ? tab : "restore";

  const [p1, setP1] = useState("");
  const [p2, setP2] = useState("");
  const [restorePass, setRestorePass] = useState("");
  const [sshConfig, setSshConfig] = useState("");
  const [fileName, setFileName] = useState<string | null>(null);
  const [fileBase64, setFileBase64] = useState("");
  const [dragOver, setDragOver] = useState(false);
  const [pairs, setPairs] = useState<BackupPair[] | null>(null);
  const [selectedPairId, setSelectedPairId] = useState<string>("");
  const [error, setError] = useState<FriendlyError | null>(null);
  const [success, setSuccess] = useState<string | null>(null);

  const mismatch = p1.length > 0 && p2.length > 0 && p1 !== p2;

  const loadArchiveFile = (file: File | undefined | null) => {
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const bytes = new Uint8Array(reader.result as ArrayBuffer);
      let bin = "";
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
      }
      setFileName(file.name);
      setFileBase64(btoa(bin));
      setPairs(null);
      setSelectedPairId("");
      setError(null);
    };
    reader.readAsArrayBuffer(file);
  };

  const handleDrop = (e: DragEvent<HTMLLabelElement>) => {
    e.preventDefault();
    setDragOver(false);
    loadArchiveFile(e.dataTransfer?.files?.[0]);
  };

  const handleExport = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setSuccess(null);
    if (p1 !== p2) {
      setError({ title: tr("backup_pass_mismatch") });
      return;
    }
    const resp = await apiFetch("POST", "/api/backup/export", csrfToken, { password: p1 });
    if (!resp.ok) {
      const errBody = await resp.json().catch(() => ({ title: "Error" }));
      setError(errBody);
      return;
    }
    const blob = await resp.blob();
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "vpn-access-backup.tvpn";
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleRestore = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setSuccess(null);
    if (!fileBase64) {
      setError({ title: tr("backup_drop_label") });
      return;
    }
    try {
      const res = await apiJson<{ needs_pair_choice?: boolean; pairs?: BackupPair[] }>(
        "POST",
        "/api/backup/restore",
        csrfToken,
        {
          archive_base64: fileBase64,
          password: restorePass,
          ssh_config: sshConfig,
          pair_id: pairs ? selectedPairId || pairs[0]?.id || null : null,
        },
      );
      if (res.needs_pair_choice && res.pairs) {
        setPairs(res.pairs);
        setSelectedPairId(res.pairs[0]?.id || "");
        return;
      }
      setPairs(null);
      setSuccess(tr("backup_restored_ok"));
      await loadState(false);
    } catch (err) {
      setError((err as ApiError)?.data || { title: "Error" });
    }
  };

  return (
    <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-5">
          <div>
            <h1 className="text-xl font-semibold tracking-tight m-0">{tr("backup_title")}</h1>
            <p className="text-sm text-muted-foreground mt-1 m-0">{tr("backup_sub")}</p>
          </div>

          {configured ? (
            <div>
              <SegmentedTabs
                value={activeTab}
                onChange={(next) => {
                  setTab(next);
                  setError(null);
                  setSuccess(null);
                }}
                items={[
                  { value: "export", label: tr("backup_tab_export") },
                  { value: "restore", label: tr("backup_tab_restore") },
                ]}
              />
            </div>
          ) : (
            <h2 className="text-base font-semibold m-0">{tr("backup_restore_title")}</h2>
          )}

          <FriendlyErrorAlert error={error} />

          {success && (
            <Alert variant="success" className="flex items-center gap-2">
              <Check className="h-4 w-4 text-primary" />
              <strong>{success}</strong>
            </Alert>
          )}

          {activeTab === "export" ? (
            <form onSubmit={(e) => void handleExport(e)} className="flex flex-col gap-4">
              <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <div className="flex flex-col gap-1.5">
                  <Label>{tr("backup_pass_label")}</Label>
                  <PasswordInput
                    required
                    value={p1}
                    onChange={(e) => setP1(e.target.value)}
                    toggleLabel={tr("show_pass")}
                  />
                </div>
                <div className="flex flex-col gap-1.5">
                  <Label>{tr("backup_pass2_label")}</Label>
                  <PasswordInput
                    required
                    error={mismatch}
                    value={p2}
                    onChange={(e) => setP2(e.target.value)}
                    toggleLabel={tr("show_pass")}
                  />
                </div>
              </div>

              {mismatch && (
                <div className="text-xs text-destructive">{tr("backup_pass_mismatch")}</div>
              )}

              <CardFooter>
                <span className="text-xs text-muted-foreground">{tr("backup_note")}</span>
                <Button type="submit" variant="default">
                  <Download className="h-4 w-4" />
                  <span>{tr("backup_export_btn")}</span>
                </Button>
              </CardFooter>
            </form>
          ) : (
            <form onSubmit={(e) => void handleRestore(e)} className="flex flex-col gap-4">
              <label
                onDragOver={(e) => {
                  e.preventDefault();
                  setDragOver(true);
                }}
                onDragLeave={() => setDragOver(false)}
                onDrop={handleDrop}
                className={cn(
                  "flex flex-col items-center justify-center gap-2 rounded-xl border border-dashed p-6 text-center text-sm cursor-pointer transition-colors",
                  dragOver
                    ? "border-primary bg-primary-soft/50 text-foreground"
                    : "border-border-strong bg-muted/35 text-muted-foreground hover:border-primary/60",
                )}
              >
                <input
                  type="file"
                  accept=".tvpn"
                  className="sr-only"
                  onChange={(e) => loadArchiveFile(e.target.files?.[0])}
                />
                <Upload className="h-5 w-5 text-muted-foreground" />
                <span className="font-medium text-foreground">
                  {fileName || tr("backup_drop_label")}
                </span>
              </label>

              <div className="flex flex-col gap-1.5">
                <Label>{tr("backup_restore_pass")}</Label>
                <PasswordInput
                  required
                  value={restorePass}
                  onChange={(e) => setRestorePass(e.target.value)}
                  toggleLabel={tr("show_pass")}
                />
              </div>

              <Disclosure summary={tr("field_ssh_config")}>
                <Input
                  value={sshConfig}
                  onChange={(e) => setSshConfig(e.target.value)}
                  placeholder="~/.ssh/config"
                />
              </Disclosure>

              {pairs && (
                <div className="flex flex-col gap-2">
                  <div className="text-xs font-semibold">{tr("backup_pick_pair")}</div>
                  {pairs.map((p) => (
                    <label
                      key={p.id}
                      className="flex items-center gap-2.5 rounded-lg border border-border bg-muted/40 px-3 py-2 text-sm cursor-pointer"
                    >
                      <input
                        type="radio"
                        name="pair_id"
                        value={p.id}
                        checked={selectedPairId === p.id}
                        onChange={() => setSelectedPairId(p.id)}
                      />
                      <span className="font-mono text-xs">
                        A {p.a_ip} · B {p.b_ip}
                      </span>
                    </label>
                  ))}
                </div>
              )}

              <CardFooter>
                {!configured ? (
                  <Button variant="outline" onClick={() => setLocation("/welcome")}>
                    {tr("back")}
                  </Button>
                ) : (
                  <span className="text-xs text-muted-foreground">{tr("backup_note")}</span>
                )}
                <Button type="submit" variant="default">
                  {tr("backup_restore_btn")}
                </Button>
              </CardFooter>
            </form>
          )}
        </CardContent>
      </Card>
    </section>
  );
}
