import { type FormEvent, useEffect, useState } from "react";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  FileCode2,
  Laptop,
  Plus,
  RefreshCw,
  Smartphone,
  Star,
  Tablet,
} from "lucide-react";
import { FriendlyErrorAlert } from "@/components/FriendlyErrorAlert";
import { Alert } from "@/components/ui/Alert";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Card, CardContent, CardFooter } from "@/components/ui/Card";
import { Dialog, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/Dialog";
import { Disclosure } from "@/components/ui/Disclosure";
import { Input, Label, Textarea } from "@/components/ui/Input";
import { SegmentedTabs } from "@/components/ui/SegmentedTabs";
import { useApp } from "@/context/AppContext";
import { apiFetch, apiJson, type ApiError } from "@/lib/api";
import { formatLocalExact, formatLocalRelative } from "@/lib/i18n";
import type { BatchIssuedItem, DeviceItem, FriendlyError, Group, Language, XrayQr } from "@/lib/types";
import { cn } from "@/lib/utils";

type DeviceModalState =
  | { kind: "add"; name: string; busy: boolean; error: FriendlyError | null }
  | { kind: "dup"; name: string; existingId?: string }
  | {
      kind: "batch";
      mode: "list" | "prefix";
      namesText: string;
      prefix: string;
      count: number;
      start: number;
      manualStart?: boolean;
      suggestedPrefix?: string;
      group: Group;
      busy: boolean;
      progress: string;
      error: FriendlyError | null;
      issued: BatchIssuedItem[] | null;
    }
  | { kind: "revoke_confirm"; reissue: boolean; group: Group; id: string; name: string; publicKey: string; busy: boolean; error: FriendlyError | null };

function DeviceIcon({ dev }: { dev: DeviceItem }) {
  if (dev.owner) return <Star className="h-4 w-4 shrink-0" />;
  const lower = (dev.name || "").toLowerCase();
  if (/(ipad|tablet|планшет|tab)/.test(lower)) return <Tablet className="h-4 w-4 shrink-0" />;
  if (/(mac|laptop|notebook|ноут|комп|pc|desktop|win|linux)/.test(lower)) {
    return <Laptop className="h-4 w-4 shrink-0" />;
  }
  return <Smartphone className="h-4 w-4 shrink-0" />;
}

function formatBytes(bytes: number, language: Language) {
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
  const index = Math.min(units.length - 1, Math.floor(Math.log(Math.max(1, bytes)) / Math.log(1024)));
  return `${new Intl.NumberFormat(language, { maximumFractionDigits: 1 }).format(bytes / 1024 ** index)} ${units[index]}`;
}

function Traffic({ device, lang }: { device: DeviceItem; lang: Language }) {
  const totals = [
    device.rx_bytes != null && `RX ${formatBytes(device.rx_bytes, lang)}`,
    device.tx_bytes != null && `TX ${formatBytes(device.tx_bytes, lang)}`,
  ].filter(Boolean);
  return totals.length ? <span className="block text-xs text-muted-foreground tabular-nums">{totals.join(" · ")}</span> : null;
}

function XrayPanel({ xray, download, copy }: { xray: XrayQr; download: string; copy: (text: string) => Promise<void> }) {
  const { tr } = useApp();
  return <section className="flex flex-col items-start gap-3">
    <strong className="text-sm">VLESS/REALITY (TCP)</strong>
    <p className="text-xs text-muted-foreground">{tr("tcp_help")}</p>
    <div className="qr-svg w-56 max-w-full rounded-xl bg-white p-3 border border-border" dangerouslySetInnerHTML={{ __html: xray.qr_svg }} />
    <div className="flex flex-wrap items-center gap-3">
      <Button variant="outline" size="sm" onClick={() => void copy(xray.link)}><Copy className="h-3.5 w-3.5" />{tr("copy_vless")}</Button>
      <a className="text-sm underline" href={download} download>Xray.txt</a>
    </div>
  </section>;
}

export function DevicesPage() {
  const {
    csrfToken,
    lang,
    tunnel,
    devices,
    selectedDeviceId,
    selectedQr, selectedXray, group, syncProgress,
    selectedMessengerText,
    ownerFiles,
    healthError,
    refreshBusy,
    handshake,
    pendingAddDeviceName,
    setPendingAddDeviceName,
    tr,
    trList,
    toast,
    selectDevice,
    loadDevices,
    refreshDevices,
    startHandshakeWatch,
    stopHandshakeWatch,
    openOperation,
  } = useApp();

  const [protocol, setProtocol] = useState<"udp" | "tcp">("udp");
  const [includeKey, setIncludeKey] = useState(false);
  const [qrChunkIdx, setQrChunkIdx] = useState(0);
  const [qrShowAll, setQrShowAll] = useState(false);
  const [revokeBusyId, setRevokeBusyId] = useState<string | null>(null);
  const [localError, setLocalError] = useState<FriendlyError | null>(null);
  const [modal, setModal] = useState<DeviceModalState | null>(null);

  useEffect(() => {
    setQrChunkIdx(0);
    setProtocol("udp");
    setIncludeKey(false);
    setQrShowAll(false);
  }, [selectedDeviceId]);

  useEffect(() => {
    if (pendingAddDeviceName !== null) {
      setModal({ kind: "add", name: pendingAddDeviceName, busy: false, error: null });
      setPendingAddDeviceName(null);
    }
  }, [pendingAddDeviceName, setPendingAddDeviceName]);

  const selected = devices.find((d) => d.id === selectedDeviceId) || null;
  const quickNames = trList("quick_device_names");

  const statusDotClass =
    tunnel && tunnel.checked
      ? tunnel.verified
        ? "bg-primary"
        : "bg-destructive"
      : "bg-muted-foreground/50";

  const statusLabel =
    tunnel && tunnel.checked
      ? tunnel.verified
        ? tr("health_ok")
        : tr("health_issue")
      : tr("health_unchecked");

  let statusMeta = "";
  if (tunnel?.checked && tunnel.at) {
    statusMeta = `${tr("last_checked")} ${formatLocalRelative(tunnel.at, lang)}`;
    if (tunnel.last_verified && !tunnel.verified) {
      statusMeta += ` · ${tr("last_verified_prefix")} ${formatLocalRelative(tunnel.last_verified, lang)}`;
    }
  }

  const copy = async (value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      toast(tr("copied_toast"));
    } catch { toast(tr("copy_failed")); }
  };

  const suggestedPrefix = modal?.kind === "batch" && modal.mode === "prefix" && !modal.manualStart && !modal.busy && !modal.issued ? modal.prefix.trim() : "";
  useEffect(() => {
    if (!suggestedPrefix) return;
    let active = true;
    const timer = window.setTimeout(async () => {
      try {
        const { start } = await apiJson<{ start: number }>("GET", `/api/devices/next-start?prefix=${encodeURIComponent(suggestedPrefix)}`, csrfToken);
        if (active) setModal(prev => prev?.kind === "batch" && !prev.manualStart ? { ...prev, start, suggestedPrefix, error: null } : prev);
      } catch (err) {
        if (active) setModal(prev => prev?.kind === "batch" ? { ...prev, error: (err as ApiError).data } : prev);
      }
    }, 120);
    return () => { active = false; window.clearTimeout(timer); };
  }, [suggestedPrefix, csrfToken, group]);

  const downloadBatch = async () => {
    if (modal?.kind !== "batch" || !modal.issued) return;
    try {
      const response = await apiFetch("POST", "/api/devices/batch-zip", csrfToken, {
        ids: modal.issued.map(item => item.id),
        expected_keys: Object.fromEntries(modal.issued.filter(item => item.public).map(item => [item.id, item.public])),
        group: modal.group,
      });
      if (!response.ok) { const e = await response.json(); throw new Error(e.hint || e.title || e.error); }
      const url = URL.createObjectURL(await response.blob());
      const a = document.createElement("a");
      a.href = url; a.download = "VPN-profiles.zip"; a.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (err) { toast((err as Error).message); }
  };

  const handleAddSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (modal?.kind !== "add") return;
    const name = modal.name;
    setModal({ ...modal, busy: true, error: null });
    try {
      const res = await apiJson<{ op_id?: string; duplicate?: boolean; name?: string; existing_id?: string }>(
        "POST",
        "/api/devices/add",
        csrfToken,
        { name },
      );
      if (res.op_id) {
        openOperation<{ duplicate?: boolean; name?: string; existing_id?: string; device_id?: string }>(
          res.op_id,
          {
            onDone: async (data) => {
              if (data.duplicate) {
                setModal({ kind: "dup", name: data.name || name, existingId: data.existing_id });
                return;
              }
              setModal(null);
              if (data.device_id) {
                await loadDevices();
                await selectDevice(data.device_id);
                await startHandshakeWatch(data.device_id);
              }
            },
            onError: (err) => {
              setModal((prev) => (prev?.kind === "add" ? { ...prev, busy: false, error: err } : prev));
            },
          },
        );
      }
    } catch (err) {
      const apiErr = err as ApiError;
      if (apiErr.status === 409 && apiErr.data?.duplicate) {
        setModal({
          kind: "dup",
          name: apiErr.data.name || name,
          existingId: apiErr.data.existing_id,
        });
      } else {
        setModal((prev) =>
          prev?.kind === "add" ? { ...prev, busy: false, error: apiErr.data || { title: "Error" } } : prev,
        );
      }
    }
  };

  const handleOpenExisting = async (name: string) => {
    setModal(null);
    const res = await apiJson<{ immediate?: boolean; device_id?: string; op_id?: string }>(
      "POST",
      "/api/devices/add",
      csrfToken,
      { name, open_existing: true },
    );
    if (res.immediate && res.device_id) {
      await loadDevices();
      await selectDevice(res.device_id);
    } else if (res.op_id) {
      openOperation<{ device_id: string }>(res.op_id, {
        onDone: async (data) => {
          await loadDevices();
          await selectDevice(data.device_id);
        },
      });
    }
  };

  const handleBatchSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (modal?.kind !== "batch") return;
    const body =
      modal.mode === "prefix"
        ? { prefix: modal.prefix, count: modal.count, start: modal.start }
        : { names_text: modal.namesText };
    setModal({ ...modal, busy: true, error: null });
    try {
      const res = await apiJson<{ op_id: string }>("POST", "/api/devices/batch", csrfToken, body);
      openOperation<{ issued: BatchIssuedItem[] }>(res.op_id, {
        onProgress: (p) => {
          setModal((prev) => (prev?.kind === "batch" ? { ...prev, progress: p.label } : prev));
        },
        onDone: async (data) => {
          setModal((prev) =>
            prev?.kind === "batch" ? { ...prev, busy: false, issued: data.issued || [] } : prev,
          );
          await loadDevices();
        },
        onError: (err) => {
          setModal((prev) => (prev?.kind === "batch" ? { ...prev, busy: false, error: err } : prev));
        },
      });
    } catch (err) {
      const apiErr = err as ApiError;
      setModal((prev) =>
        prev?.kind === "batch"
          ? { ...prev, busy: false, error: apiErr.data || { title: "Error" } }
          : prev,
      );
    }
  };

  const handleRevokeVerify = async (id: string, reissue = false) => {
    setRevokeBusyId(id);
    setLocalError(null);
    try {
      const res = await apiJson<{ op_id: string }>(
        "POST",
        `/api/devices/${encodeURIComponent(id)}/revoke/verify`,
        csrfToken,
        {},
      );
      openOperation<{ name: string; public: string }>(res.op_id, {
        onDone: (data) => {
          setRevokeBusyId(null);
          if (selected?.public && selected.public !== data.public) {
            setLocalError({ title: tr("identity_changed") }); return;
          }
          setModal({
            kind: "revoke_confirm", reissue, group,
            id,
            name: data.name,
            publicKey: data.public,
            busy: false,
            error: null,
          });
        },
        onError: (err) => {
          setRevokeBusyId(null);
          setLocalError(err);
        },
      });
    } catch (err) {
      setRevokeBusyId(null);
      const apiErr = err as ApiError;
      toast(apiErr?.data?.error || apiErr?.data?.title || "Error");
    }
  };

  const handleRevokeConfirm = async () => {
    if (modal?.kind !== "revoke_confirm") return;
    setModal({ ...modal, busy: true, error: null });
    try {
      const res = await apiJson<{ op_id: string }>(
        "POST",
        `/api/devices/${encodeURIComponent(modal.id)}/${modal.reissue ? "reissue" : "revoke/confirm"}`,
        csrfToken,
        { name: modal.name, public: modal.publicKey, group: modal.group, confirmed: true },
      );
      openOperation<{ device_id?: string }>(res.op_id, {
        onDone: async (data) => {
          setModal(null);
          await loadDevices();
          if (modal.reissue && data.device_id) {
            await selectDevice(data.device_id);
            await startHandshakeWatch(data.device_id);
          }
        },
        onError: (err) => {
          setModal((prev) =>
            prev?.kind === "revoke_confirm" ? { ...prev, busy: false, error: err } : prev,
          );
        },
      });
    } catch (err) {
      const apiErr = err as ApiError;
      setModal((prev) =>
        prev?.kind === "revoke_confirm"
          ? { ...prev, busy: false, error: apiErr.data || { title: "Error" } }
          : prev,
      );
    }
  };

  const chunks = selectedQr?.chunks || [];
  const totalChunks = chunks.length;
  const safeChunkIdx = Math.min(qrChunkIdx, Math.max(0, totalChunks - 1));

  return (
    <section className="mx-auto max-w-5xl px-4 py-6 sm:px-6 animate-view-enter flex flex-col gap-5">
      {/* Tunnel Status Strip */}
      <div className="rounded-2xl border border-border bg-card px-4 py-3 flex flex-col gap-2.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2 text-sm">
            <span className={cn("h-2.5 w-2.5 rounded-full shrink-0", statusDotClass)} />
            <strong>{statusLabel}</strong>
            {statusMeta && (
              <span
                className="text-xs text-muted-foreground tabular-nums"
                title={tunnel?.at ? formatLocalExact(tunnel.at, lang) : undefined}
              >
                · {statusMeta}
              </span>
            )}
          </div>

          <div className="flex items-center gap-3">
            <Button
              variant="link"
              size="sm"
              loading={refreshBusy}
              onClick={() => void refreshDevices()}
            >
              {!refreshBusy && <RefreshCw className="h-3.5 w-3.5" />}
              <span>{syncProgress || tr("sync")}</span>
            </Button>
          </div>
        </div>

        <FriendlyErrorAlert error={healthError || localError} />

        {tunnel?.details && (
          <Disclosure summary={tr("tech_details")}>
            <pre className="m-0 whitespace-pre-wrap break-all font-mono text-xs text-muted-foreground">
              {tunnel.details}
            </pre>
          </Disclosure>
        )}
      </div>

      {/* Main Split Layout */}
      <div className="grid grid-cols-1 gap-5 md:grid-cols-[280px_1fr] items-start">
        {/* Sidebar */}
        <div className="flex flex-col gap-2.5">
          <Button
            variant="default"
            className="w-full"
            onClick={() => setModal({ kind: "add", name: "", busy: false, error: null })}
          >
            <Plus className="h-4 w-4" />
            <span>{tr("add_device")}</span>
          </Button>

          <div className="flex flex-col gap-1.5">
            {devices.map((dev) => {
              const seenText =
                dev.seen !== null && dev.seen !== undefined
                  ? dev.seen > 0
                    ? formatLocalRelative(dev.seen, lang)
                    : tr("never_seen")
                  : dev.local_available
                    ? tr("local_saved")
                    : tr("local_missing");
              const dotClass =
                dev.seen && dev.seen > 0
                  ? "bg-primary"
                  : dev.local_available
                    ? "bg-muted-foreground/45"
                    : "bg-warning";
              const isSelected = dev.id === selectedDeviceId;

              return (
                <button
                  key={dev.id}
                  type="button"
                  onClick={() => void selectDevice(dev.id)}
                  className={cn(
                    "flex items-center gap-3 rounded-xl border p-2.5 text-left transition-all cursor-pointer",
                    isSelected
                      ? "border-primary bg-card shadow-xs ring-1 ring-primary/25"
                      : "border-transparent bg-card/60 hover:bg-card hover:border-border",
                  )}
                >
                  <div
                    className={cn(
                      "flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border",
                      isSelected
                        ? "border-primary/25 bg-primary-soft text-primary"
                        : "border-border bg-muted text-muted-foreground",
                    )}
                  >
                    <DeviceIcon dev={dev} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate text-sm font-medium text-foreground">
                        {dev.name}
                      </span>
                      <span className="flex items-center gap-1.5 shrink-0">
                        {dev.duplicate_source && (
                          <Badge>
                            {dev.duplicate_source === "local"
                              ? tr("duplicate_tag_local")
                              : tr("duplicate_tag_gateway")}
                          </Badge>
                        )}
                        <span className={cn("h-2 w-2 rounded-full", dotClass)} />
                      </span>
                    </div>
                    <div className="truncate text-xs text-muted-foreground">{seenText}</div>
                    <Traffic device={dev} lang={lang} />
                  </div>
                </button>
              );
            })}
          </div>

          <Button
            variant="ghost"
            size="sm"
            className="w-full"
            onClick={() =>
              setModal({
                kind: "batch", group,
                mode: "list",
                namesText: "",
                prefix: "Guest",
                count: 3,
                start: 1,
                busy: false,
                progress: "",
                error: null,
                issued: null,
              })
            }
          >
            {tr("add_batch")}
          </Button>
        </div>

        {/* Detail Card */}
        <div>
          {selected && selected.owner && (
            <Card>
              <CardContent className="flex flex-col gap-4">
                <div>
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-lg font-semibold m-0">{selected.name}</h2>
                    <Badge variant="accent">{tr("owner_badge")}</Badge>
                  </div>
                  <div className="text-xs text-muted-foreground mt-0.5">
                    {[
                      selected.local_available ? tr("local_saved") : tr("local_missing"),
                      selected.seen !== null && selected.seen !== undefined
                        ? selected.seen > 0
                          ? `${tr("seen_prefix")} ${formatLocalRelative(selected.seen, lang)}`
                          : tr("never_seen")
                        : tr("status_unchecked"),
                    ].join(" · ")}
                  </div>
                </div>

                <p className="text-xs text-muted-foreground m-0">{tr("owner_formats")}</p>
                {selectedQr && <section className="flex flex-col gap-2">
                  <strong className="text-sm">AmneziaVPN (UDP)</strong>
                  <span className="text-xs text-muted-foreground">{tr("qr_scan_title")}</span>
                  <div className="flex flex-wrap gap-3">{selectedQr.chunks.map((svg, i) => <div key={i}>
                    <div className="qr-svg w-56 max-w-full rounded-xl bg-white p-3 border border-border" dangerouslySetInnerHTML={{ __html: svg }} />
                    <span className="text-xs text-muted-foreground">{tr("qr_code_of", {i: i+1, n: selectedQr.chunks.length})}</span>
                  </div>)}</div>
                </section>}
                {selectedXray && <XrayPanel xray={selectedXray} download="/api/owner/download/A-Xray.txt" copy={copy} />}

                <div className="flex flex-wrap gap-2">
                  {ownerFiles.length > 0 ? (
                    ownerFiles.map((file) => (
                      <a
                        key={file}
                        href={`/api/owner/download/${encodeURIComponent(file)}`}
                        download={file}
                        className="inline-flex items-center gap-2 rounded-lg border border-border bg-muted/50 px-3 py-2 text-xs font-medium text-foreground hover:border-border-strong hover:bg-muted transition-colors no-underline"
                      >
                        <Download className="h-3.5 w-3.5" />
                        <span>{file}</span>
                      </a>
                    ))
                  ) : (
                    <span className="text-xs text-muted-foreground">{tr("local_missing")}</span>
                  )}
                </div>
              </CardContent>
            </Card>
          )}

          {selected && !selected.owner && (
            <Card>
              <CardContent className="flex flex-col gap-5">
                <div>
                  <h2 className="text-lg font-semibold m-0">{selected.name}</h2>
                  <div className="text-xs text-muted-foreground mt-0.5">
                    {[
                      selected.local_available ? tr("local_saved") : tr("local_missing"),
                      selected.seen !== null && selected.seen !== undefined
                        ? selected.seen > 0
                          ? `${tr("seen_prefix")} ${formatLocalRelative(selected.seen, lang)}`
                          : tr("never_seen")
                        : tr("status_unchecked"),
                    ].join(" · ")}
                  </div>
                </div>

                {selectedXray && <SegmentedTabs value={protocol} onChange={setProtocol} items={[
                  {value: "udp", label: "AmneziaWG (UDP)"}, {value: "tcp", label: "VLESS/REALITY (TCP)"},
                ]} />}
                {protocol === "tcp" && selectedXray ? (
                  <XrayPanel xray={selectedXray} download={`/api/devices/${encodeURIComponent(selected.id)}/download/xray`} copy={copy} />
                ) : selected.local_available && selectedQr ? (
                  <>
                    <div className="flex flex-col items-center gap-3.5 py-2">
                      <div className="text-xs text-muted-foreground">{tr("qr_scan_title")}</div>

                      {qrShowAll ? (
                        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 w-full justify-items-center">
                          {chunks.map((svg, idx) => (
                            <div key={idx} className="flex flex-col items-center gap-1.5">
                              <div
                                className="qr-svg w-52 rounded-xl bg-white p-3.5 shadow-sm border border-border"
                                dangerouslySetInnerHTML={{ __html: svg }}
                              />
                              <span className="text-xs text-muted-foreground tabular-nums">
                                {tr("qr_code_of", { i: idx + 1, n: totalChunks })}
                              </span>
                            </div>
                          ))}
                        </div>
                      ) : (
                        <>
                          <div
                            className="qr-svg w-64 max-w-full rounded-2xl bg-white p-4 shadow-sm border border-border"
                            dangerouslySetInnerHTML={{ __html: chunks[safeChunkIdx] || "" }}
                          />
                          {totalChunks > 1 && (
                            <div className="flex items-center gap-2">
                              <Button
                                variant="outline"
                                size="sm"
                                disabled={safeChunkIdx === 0}
                                onClick={() => setQrChunkIdx((i) => Math.max(0, i - 1))}
                              >
                                <ChevronLeft className="h-3.5 w-3.5" />
                                <span>{tr("qr_prev")}</span>
                              </Button>
                              <span className="px-2 text-xs text-muted-foreground tabular-nums">
                                {tr("qr_code_of", { i: safeChunkIdx + 1, n: totalChunks })}
                              </span>
                              <Button
                                variant="outline"
                                size="sm"
                                disabled={safeChunkIdx >= totalChunks - 1}
                                onClick={() =>
                                  setQrChunkIdx((i) => Math.min(totalChunks - 1, i + 1))
                                }
                              >
                                <span>{tr("qr_next")}</span>
                                <ChevronRight className="h-3.5 w-3.5" />
                              </Button>
                            </div>
                          )}
                        </>
                      )}

                      {totalChunks > 1 && (
                        <Button
                          variant="link"
                          size="sm"
                          onClick={() => setQrShowAll((v) => !v)}
                        >
                          {qrShowAll ? tr("qr_show_one") : tr("qr_show_all")}
                        </Button>
                      )}
                    </div>

                    {/* Handshake Watcher */}
                    {handshake.status === "waiting" ? (
                      <Alert variant="accent" className="flex items-center justify-between gap-3">
                        <div className="flex items-center gap-2.5 text-xs sm:text-sm">
                          <span className="h-2.5 w-2.5 rounded-full bg-primary animate-pulse-ring shrink-0" />
                          <span>{handshake.message}</span>
                        </div>
                        <Button
                          variant="link"
                          size="sm"
                          onClick={() => stopHandshakeWatch(true)}
                        >
                          {tr("watch_stop")}
                        </Button>
                      </Alert>
                    ) : handshake.status === "connected" ? (
                      <Alert variant="success" className="flex items-center gap-2 text-xs sm:text-sm">
                        <Check className="h-4 w-4 text-primary shrink-0" />
                        <strong>{handshake.message}</strong>
                      </Alert>
                    ) : handshake.status ? (
                      <Alert variant="warning" className="flex items-center justify-between gap-3">
                        <span className="text-xs sm:text-sm">{handshake.message}</span>
                        <Button
                          variant="link"
                          size="sm"
                          onClick={() => void startHandshakeWatch(selected.id)}
                        >
                          {tr("watch_start")}
                        </Button>
                      </Alert>
                    ) : (
                      <div>
                        <Button
                          variant="link"
                          size="sm"
                          onClick={() => void startHandshakeWatch(selected.id)}
                        >
                          <RefreshCw className="h-3.5 w-3.5" />
                          <span>{tr("watch_start")}</span>
                        </Button>
                      </div>
                    )}
                  </>
                ) : (
                  <div className="flex flex-col items-start gap-2 text-sm text-muted-foreground">
                    {tr("local_missing")}
                    {selected.gateway_known && !selected.duplicate_source && <Button variant="outline" size="sm" loading={revokeBusyId === selected.id}
                      onClick={() => void handleRevokeVerify(selected.id, true)}>{tr("reissue")}</Button>}
                  </div>
                )}

                <CardFooter>
                  {selected.local_available && selectedQr ? (
                    <div className="flex flex-wrap items-center gap-2">
                      <a
                        href={`/api/devices/${encodeURIComponent(selected.id)}/download/card`}
                        download
                        className="inline-flex h-8.5 items-center gap-1.5 rounded-md border border-border bg-card px-3 text-xs font-medium text-foreground hover:border-border-strong hover:bg-muted/50 transition-colors no-underline"
                      >
                        <FileCode2 className="h-3.5 w-3.5" />
                        <span>{tr("share_html_btn")}</span>
                      </a>
                      <a
                        href={`/api/devices/${encodeURIComponent(selected.id)}/download/conf`}
                        download
                        className="inline-flex h-8.5 items-center gap-1.5 rounded-md border border-border bg-card px-3 text-xs font-medium text-foreground hover:border-border-strong hover:bg-muted/50 transition-colors no-underline"
                      >
                        <Download className="h-3.5 w-3.5" />
                        <span>{tr("share_conf_btn")}</span>
                      </a>
                      <Button variant="outline" size="sm" onClick={() => void copy(selectedQr.share_link)}><Copy className="h-3.5 w-3.5" />{tr("copy_vpn")}</Button>
                      <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={includeKey} onChange={(e) => setIncludeKey(e.target.checked)} />{tr("include_key")}</label>
                      <Button variant="outline" size="sm" onClick={() => void copy(includeKey ? `${selectedMessengerText}\n\n${tr("key_import")}\n${selectedQr.share_link}` : selectedMessengerText)}>
                        <Copy className="h-3.5 w-3.5" />
                        <span>{tr("share_msg_btn")}</span>
                      </Button>
                    </div>
                  ) : (
                    <div />
                  )}

                  <Button
                    variant="linkDestructive"
                    size="sm"
                    loading={revokeBusyId === selected.id}
                    onClick={() => void handleRevokeVerify(selected.id)}
                  >
                    {tr("revoke_btn")}
                  </Button>
                </CardFooter>
              </CardContent>
            </Card>
          )}
        </div>
      </div>

      {/* Add Device Modal */}
      {modal?.kind === "add" && (
        <Dialog open onClose={() => setModal(null)} closeLabel={tr("cancel")}>
          <form onSubmit={(e) => void handleAddSubmit(e)} className="flex flex-col gap-4">
            <DialogHeader>
              <DialogTitle>{tr("add_modal_title")}</DialogTitle>
            </DialogHeader>

            <div className="flex flex-col gap-2">
              <Label>{tr("add_modal_label")}</Label>
              <Input
                autoFocus
                required
                value={modal.name}
                onChange={(e) => setModal({ ...modal, name: e.target.value })}
                placeholder={tr("add_modal_ph")}
              />
              <div className="flex flex-wrap gap-1.5 pt-1">
                {quickNames.map((label) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() => setModal({ ...modal, name: label })}
                    className={cn(
                      "rounded-full border px-3 py-1 text-xs font-medium transition-colors cursor-pointer",
                      modal.name === label
                        ? "border-primary bg-primary-soft text-primary"
                        : "border-border bg-muted/50 text-foreground-secondary hover:border-primary hover:text-primary",
                    )}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            <FriendlyErrorAlert error={modal.error} />

            <DialogFooter>
              <Button type="button" variant="outline" onClick={() => setModal(null)}>
                {tr("cancel")}
              </Button>
              <Button type="submit" variant="default" loading={modal.busy}>
                {tr("add_modal_btn")}
              </Button>
            </DialogFooter>
          </form>
        </Dialog>
      )}

      {/* Duplicate Name Modal */}
      {modal?.kind === "dup" && (
        <Dialog open onClose={() => setModal(null)} closeLabel={tr("cancel")}>
          <DialogHeader>
            <DialogTitle>{tr("dup_title", { name: modal.name })}</DialogTitle>
            <DialogDescription>{tr("dup_body")}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => setModal({ kind: "add", name: "", busy: false, error: null })}
            >
              {tr("dup_rename")}
            </Button>
            <Button variant="default" onClick={() => void handleOpenExisting(modal.name)}>
              {tr("dup_open")}
            </Button>
          </DialogFooter>
        </Dialog>
      )}

      {/* Batch Add Modal */}
      {modal?.kind === "batch" && (
        <Dialog open onClose={() => setModal(null)} closeLabel={tr("cancel")}>
          <DialogHeader>
            <DialogTitle>{tr("batch_title")}</DialogTitle>
          </DialogHeader>

          {modal.issued ? (
            <div className="mt-4 flex flex-col gap-3">
              <Alert variant="success">{tr("batch_done_title", { n: modal.issued.length })}</Alert>
              <div className="flex flex-col gap-2 max-h-64 overflow-y-auto">
                {modal.issued.map((item) => (
                  <div
                    key={item.id}
                    className="flex items-center justify-between gap-2 rounded-lg border border-border px-3 py-2 text-sm"
                  >
                    <span className="truncate font-medium">{item.name}</span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <a
                        href={`/api/devices/${encodeURIComponent(item.id)}/download/conf`}
                        download
                        className="rounded-md border border-border px-2.5 py-1 text-xs font-medium text-foreground hover:bg-muted no-underline"
                      >
                        .conf
                      </a>
                      <a
                        href={`/api/devices/${encodeURIComponent(item.id)}/download/card`}
                        download
                        className="rounded-md border border-border px-2.5 py-1 text-xs font-medium text-foreground hover:bg-muted no-underline"
                      >
                        HTML
                      </a>
                    </div>
                  </div>
                ))}
              </div>
              <DialogFooter>
                <Button variant="outline" onClick={() => void downloadBatch()}><Download className="h-4 w-4" />{tr("download_zip")}</Button>
                <Button variant="default" onClick={() => setModal(null)}>
                  {tr("go_devices")}
                </Button>
              </DialogFooter>
            </div>
          ) : (
            <form onSubmit={(e) => void handleBatchSubmit(e)} className="mt-4 flex flex-col gap-4">
              <div>
                <SegmentedTabs
                  value={modal.mode}
                  onChange={(mode) => setModal({ ...modal, mode })}
                  items={[
                    { value: "list", label: tr("batch_mode_list") },
                    { value: "prefix", label: tr("batch_mode_prefix") },
                  ]}
                />
              </div>

              {modal.mode === "list" ? (
                <div className="flex flex-col gap-1.5">
                  <Label>{tr("batch_list_label")}</Label>
                  <Textarea
                    rows={5}
                    value={modal.namesText}
                    onChange={(e) => setModal({ ...modal, namesText: e.target.value })}
                    placeholder={tr("batch_list_ph")}
                  />
                </div>
              ) : (
                <div className="flex flex-col gap-3">
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <div className="flex flex-col gap-1.5">
                      <Label>{tr("batch_prefix_label")}</Label>
                      <Input
                        value={modal.prefix}
                        onChange={(e) => setModal({ ...modal, prefix: e.target.value, manualStart: false, suggestedPrefix: undefined })}
                      />
                    </div>
                    <div className="flex flex-col gap-1.5">
                      <Label>{tr("batch_count_label")}</Label>
                      <Input
                        type="number"
                        min={1}
                        max={50}
                        value={modal.count}
                        onChange={(e) => setModal({ ...modal, count: Number(e.target.value || 1) })}
                      />
                    </div>
                  </div>
                  <div className="flex flex-col gap-1.5">
                    <Label>{tr("batch_start_label")}</Label>
                    <Input
                      type="number"
                      min={1}
                      value={modal.start}
                      onChange={(e) => setModal({ ...modal, start: Number(e.target.value || 1), manualStart: true })}
                    />
                  </div>
                </div>
              )}

              {modal.progress && (
                <div className="text-xs text-muted-foreground">{modal.progress}</div>
              )}

              <FriendlyErrorAlert error={modal.error} />

              <DialogFooter>
                <Button type="button" variant="outline" onClick={() => setModal(null)}>
                  {tr("cancel")}
                </Button>
                <Button type="submit" variant="default" loading={modal.busy} disabled={modal.mode === "prefix" && !modal.manualStart && modal.suggestedPrefix !== modal.prefix.trim()}>
                  {tr("batch_submit")}
                </Button>
              </DialogFooter>
            </form>
          )}
        </Dialog>
      )}

      {/* Revoke Confirm Modal */}
      {modal?.kind === "revoke_confirm" && (
        <Dialog open onClose={() => setModal(null)} closeLabel={tr("cancel")}>
          <DialogHeader>
            <DialogTitle>{tr(modal.reissue ? "reissue_title" : "revoke_confirm_title", { name: modal.name })}</DialogTitle>
            <DialogDescription>{tr(modal.reissue ? "reissue_body" : "revoke_confirm_body")} {tr("xray_reload_note")}</DialogDescription>
          </DialogHeader>
          <div className="mt-3">
            <FriendlyErrorAlert error={modal.error} />
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setModal(null)}>
              {tr("cancel")}
            </Button>
            <Button
              variant="destructive"
              loading={modal.busy}
              onClick={() => void handleRevokeConfirm()}
            >
              {tr(modal.reissue ? "reissue" : "revoke_confirm_btn")}
            </Button>
          </DialogFooter>
        </Dialog>
      )}
    </section>
  );
}
