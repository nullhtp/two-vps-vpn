import { useEffect, useRef, useState } from "react";
import { BookOpen, Check, Loader2 } from "lucide-react";
import { useLocation } from "wouter";
import { FriendlyErrorAlert } from "@/components/FriendlyErrorAlert";
import { VpsGuideModal } from "@/components/VpsGuideModal";
import { Alert } from "@/components/ui/Alert";
import { Button } from "@/components/ui/Button";
import { Card, CardContent, CardFooter } from "@/components/ui/Card";
import { Disclosure } from "@/components/ui/Disclosure";
import { Input, Label, PasswordInput, Textarea } from "@/components/ui/Input";
import { Switch } from "@/components/ui/Switch";
import { useApp } from "@/context/AppContext";
import { apiFetch, apiJson, type ApiError } from "@/lib/api";
import type {
  FieldError,
  FriendlyError,
  InstallDoneInfo,
  PreflightPlan,
  ServerDraft,
  SetupDraft,
} from "@/lib/types";
import { cn } from "@/lib/utils";

type SetupStep = "form" | "review" | "installing" | "done";

function milestoneForStage(stage: string): number {
  switch (stage) {
    case "connecting":
    case "inspecting":
      return 0;
    case "verifying_image":
    case "docker":
    case "upload":
    case "loading_image":
    case "configuring":
      return 1;
    case "linking":
    case "validating":
      return 2;
    case "starting":
    case "profiles":
      return 3;
    case "checking_link":
    case "link_ready":
    case "link_pending":
      return 4;
    default:
      return 0;
  }
}

export function SetupPage() {
  const {
    csrfToken,
    configured,
    defaultSni,
    hosts,
    lang,
    tr,
    toast,
    loadState,
    openOperation,
    runHealthCheck,
    healthBusy,
    setPendingAddDeviceName,
  } = useApp();
  const [, setLocation] = useLocation();

  const [step, setStep] = useState<SetupStep>("form");
  const [mode, setMode] = useState<"preflight" | "install">("install");
  const [draft, setDraft] = useState<SetupDraft>(() => ({
    a: {
      address: hosts?.a_address || "",
      login: hosts?.a_login || "root",
      port: hosts?.a_port ? String(hosts.a_port) : "22",
      password: "",
    },
    b: {
      address: hosts?.b_address || "",
      login: hosts?.b_login || "root",
      port: hosts?.b_port ? String(hosts.b_port) : "22",
      password: "",
    },
    ssh_config: hosts?.ssh_config || "",
    sni: defaultSni,
    enroll_key: true,
  }));

  const [pasteOpen, setPasteOpen] = useState<{ A: boolean; B: boolean }>({ A: false, B: false });
  const [pasteText, setPasteText] = useState<{ A: string; B: string }>({ A: "", B: "" });
  const [flash, setFlash] = useState(false);
  const [fieldErrors, setFieldErrors] = useState<FieldError[]>([]);
  const [error, setError] = useState<FriendlyError | null>(null);
  const [plan, setPlan] = useState<PreflightPlan | null>(null);
  const [milestoneIdx, setMilestoneIdx] = useState(0);
  const [liveLabel, setLiveLabel] = useState("");
  const [uploadPct, setUploadPct] = useState<number | null>(null);
  const [uploadText, setUploadText] = useState("");
  const [doneInfo, setDoneInfo] = useState<InstallDoneInfo | null>(null);
  const [guideOpen, setGuideOpen] = useState(false);
  const activeOpIdRef = useRef<string | null>(null);

  useEffect(() => {
    if (hosts && step === "form" && !draft.a.address && !draft.b.address) {
      setDraft((prev) => ({
        ...prev,
        a: {
          ...prev.a,
          address: hosts.a_address || "",
          login: hosts.a_login || "root",
          port: hosts.a_port ? String(hosts.a_port) : "22",
        },
        b: {
          ...prev.b,
          address: hosts.b_address || "",
          login: hosts.b_login || "root",
          port: hosts.b_port ? String(hosts.b_port) : "22",
        },
        ssh_config: hosts.ssh_config || "",
      }));
    }
    // Sync initial host prefill only when hosts arrive
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hosts]);

  const fieldErrorFor = (server: "A" | "B", field: string) =>
    fieldErrors.find((e) => e.server === server && e.field === field)?.message || "";

  const updateServer = (role: "A" | "B", patch: Partial<ServerDraft>) => {
    setDraft((prev) => ({
      ...prev,
      [role === "A" ? "a" : "b"]: {
        ...(role === "A" ? prev.a : prev.b),
        ...patch,
      },
    }));
  };

  const applyPaste = async (role: "A" | "B") => {
    const parsed = await apiJson<{
      address?: string;
      login?: string;
      port?: number;
      password?: string;
    }>("POST", "/api/setup/parse-snippet", csrfToken, { text: pasteText[role] });
    if (parsed.address || parsed.password || parsed.login || parsed.port) {
      updateServer(role, {
        ...(parsed.address ? { address: parsed.address } : {}),
        ...(parsed.login ? { login: parsed.login } : {}),
        ...(parsed.port ? { port: String(parsed.port) } : {}),
        ...(parsed.password ? { password: parsed.password } : {}),
      });
      setPasteOpen((prev) => ({ ...prev, [role]: false }));
      setFlash(true);
      toast(tr("paste_applied"));
      window.setTimeout(() => setFlash(false), 800);
    } else {
      toast(tr("paste_empty"));
    }
  };

  const startPreflight = async () => {
    setFieldErrors([]);
    setError(null);
    setMilestoneIdx(0);
    setLiveLabel("");
    setUploadPct(null);
    setMode("preflight");
    try {
      const res = await apiJson<{ op_id: string }>(
        "POST",
        "/api/setup/preflight",
        csrfToken,
        draft,
      );
      activeOpIdRef.current = res.op_id;
      setStep("installing");
      openOperation<PreflightPlan>(res.op_id, {
        onProgress: (p) => setLiveLabel(p.label),
        onDone: (data) => {
          activeOpIdRef.current = null;
          setPlan(data);
          setStep("review");
        },
        onError: (err) => {
          activeOpIdRef.current = null;
          setError(err);
          setStep("form");
        },
      });
    } catch (err) {
      const apiErr = err as ApiError;
      if (apiErr?.data?.field_errors) {
        setFieldErrors(apiErr.data.field_errors);
      } else {
        setError(apiErr?.data || { title: "Error" });
      }
    }
  };

  const startInstall = async () => {
    setError(null);
    setMilestoneIdx(0);
    setLiveLabel("");
    setUploadPct(null);
    setMode("install");
    try {
      const res = await apiJson<{ op_id: string }>("POST", "/api/setup/install", csrfToken, draft);
      activeOpIdRef.current = res.op_id;
      setStep("installing");
      openOperation<InstallDoneInfo>(res.op_id, {
        onProgress: (p) => {
          const nextIdx = milestoneForStage(p.stage);
          setMilestoneIdx((prev) => (nextIdx > prev ? nextIdx : prev));
          setLiveLabel(p.label);
          if (p.stage === "upload" && p.total && p.total > 0) {
            const sentMb = ((p.sent || 0) / (1024 * 1024)).toFixed(1);
            const totalMb = (p.total / (1024 * 1024)).toFixed(1);
            setUploadPct(Math.min(100, Math.round(((p.sent || 0) / p.total) * 100)));
            setUploadText(`${p.label} (${sentMb} / ${totalMb} MB)`);
          } else {
            setUploadPct(null);
          }
        },
        onDone: async (data) => {
          activeOpIdRef.current = null;
          setDoneInfo(data);
          setStep("done");
          await loadState(true);
        },
        onError: (err) => {
          activeOpIdRef.current = null;
          setError(err);
          setStep("form");
        },
      });
    } catch (err) {
      const apiErr = err as ApiError;
      if (apiErr?.data?.field_errors) setFieldErrors(apiErr.data.field_errors);
      else setError(apiErr?.data || { title: "Error" });
      setStep("form");
    }
  };

  const cancelActiveOp = async () => {
    if (activeOpIdRef.current) {
      await apiFetch(
        "POST",
        `/api/events/${encodeURIComponent(activeOpIdRef.current)}/cancel`,
        csrfToken,
        {},
      ).catch(() => {});
    }
  };

  const stepCaptionMap: Record<SetupStep, string> = {
    form: tr("wiz_step_1"),
    review: tr("wiz_step_2"),
    installing: tr("wiz_step_3"),
    done: tr("wiz_step_4"),
  };

  if (step === "review" && plan) {
    const p = plan.ports;
    return (
      <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
        <Card>
          <CardContent className="flex flex-col gap-5">
            <div>
              <div className="text-xs font-semibold uppercase tracking-wider text-primary mb-1">
                {stepCaptionMap.review}
              </div>
              <h1 className="text-xl font-semibold tracking-tight m-0">{tr("review_title")}</h1>
              <p className="text-sm text-muted-foreground mt-1 m-0">{tr("review_sub")}</p>
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div className="rounded-xl border border-border bg-muted/40 p-3.5">
                <div className="text-xs text-muted-foreground">{tr("server_a_title")}</div>
                <div className="font-mono text-sm font-medium mt-0.5">{plan.a_ip}</div>
              </div>
              <div className="rounded-xl border border-border bg-muted/40 p-3.5">
                <div className="text-xs text-muted-foreground">{tr("server_b_title")}</div>
                <div className="font-mono text-sm font-medium mt-0.5">{plan.b_ip}</div>
              </div>
            </div>

            <Disclosure summary={tr("review_ports_toggle")}>
              <p className="text-xs mb-1">SNI · {plan.sni}</p>
              <pre className="m-0 whitespace-pre-wrap font-mono text-xs text-muted-foreground">
                {`A: TCP ${p.a_tcp}, UDP ${p.a_udp}, Relay TCP ${p.relay_tcp}, Relay UDP ${p.relay_udp}\nB: TCP ${p.b_tcp}, UDP ${p.b_udp}\nIPv6: UDP ${p.transit}`}
              </pre>
            </Disclosure>

            <FriendlyErrorAlert error={error} />

            <CardFooter>
              <Button variant="outline" onClick={() => setStep("form")}>
                {tr("review_edit_btn")}
              </Button>
              <Button variant="default" onClick={() => void startInstall()}>
                {tr("review_install_btn")}
              </Button>
            </CardFooter>
          </CardContent>
        </Card>
      </section>
    );
  }

  if (step === "installing") {
    const isPreflight = mode === "preflight";
    const milestones = isPreflight
      ? [tr("milestone_connect")]
      : [
          tr("milestone_connect"),
          tr("milestone_prepare"),
          tr("milestone_link"),
          tr("milestone_start"),
          tr("milestone_verify"),
        ];

    return (
      <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
        <Card>
          <CardContent className="flex flex-col gap-5">
            <div>
              <div className="text-xs font-semibold uppercase tracking-wider text-primary mb-1">
                {stepCaptionMap.installing}
              </div>
              <h1 className="text-xl font-semibold tracking-tight m-0">
                {isPreflight ? tr("preflight_title") : tr("install_title")}
              </h1>
              <p className="text-sm text-muted-foreground mt-1 m-0">
                {isPreflight ? tr("preflight_sub") : tr("install_sub")}
              </p>
            </div>

            <div className="flex flex-col gap-2">
              {milestones.map((label, idx) => {
                const isDone = idx < milestoneIdx;
                const isActive = idx === milestoneIdx;
                return (
                  <div
                    key={label}
                    className={cn(
                      "flex items-center gap-3 rounded-xl border px-3.5 py-2.5 text-sm transition-colors",
                      isDone
                        ? "border-primary/25 bg-primary-soft/45 text-foreground"
                        : isActive
                          ? "border-primary bg-muted/60 text-foreground font-medium"
                          : "border-border bg-muted/20 text-muted-foreground",
                    )}
                  >
                    <span
                      className={cn(
                        "inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-semibold",
                        isDone
                          ? "bg-primary text-primary-foreground"
                          : isActive
                            ? "bg-primary-soft text-primary"
                            : "bg-muted text-muted-foreground",
                      )}
                    >
                      {isDone ? (
                        <Check className="h-3.5 w-3.5" />
                      ) : isActive ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        idx + 1
                      )}
                    </span>
                    <span>{label}</span>
                  </div>
                );
              })}
            </div>

            {liveLabel && <div className="text-xs text-muted-foreground">{liveLabel}</div>}

            {uploadPct !== null && (
              <div className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between text-xs">
                  <span className="text-muted-foreground">{uploadText}</span>
                  <strong className="tabular-nums">{uploadPct}%</strong>
                </div>
                <progress className="vpn-progress" max={100} value={uploadPct} />
              </div>
            )}

            <CardFooter>
              <div />
              <Button variant="outline" size="sm" onClick={() => void cancelActiveOp()}>
                {tr("cancel")}
              </Button>
            </CardFooter>
          </CardContent>
        </Card>
      </section>
    );
  }

  if (step === "done" && doneInfo) {
    const ok = Boolean(doneInfo.verified);
    const openFirstPhone = () => {
      const suggested =
        doneInfo.suggested_device || (lang === "ru" ? "Мой телефон" : "My Phone");
      setPendingAddDeviceName(suggested);
      setLocation("/devices");
    };

    const recheck = async () => {
      const verified = await runHealthCheck();
      if (verified) {
        setDoneInfo((prev) => (prev ? { ...prev, verified: true } : prev));
      }
    };

    return (
      <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
        <Card>
          <CardContent className="flex flex-col gap-5">
            <div>
              <div className="text-xs font-semibold uppercase tracking-wider text-primary mb-1">
                {stepCaptionMap.done}
              </div>
              <Alert variant={ok ? "success" : "warning"} className="mt-2 flex flex-col gap-1">
                <h2 className="text-base font-semibold m-0">
                  {ok ? tr("done_verified_title") : tr("done_pending_title")}
                </h2>
                <p className="text-sm text-foreground-secondary m-0">
                  {ok ? tr("done_verified_sub") : tr("done_pending_sub")}
                </p>
              </Alert>
            </div>

            <div className="flex flex-wrap items-center gap-3">
              <Button variant="default" onClick={openFirstPhone}>
                {ok ? tr("connect_first_phone") : tr("connect_anyway")}
              </Button>
              {!ok && (
                <Button variant="outline" loading={healthBusy} onClick={() => void recheck()}>
                  {tr("check_again")}
                </Button>
              )}
              <Button variant="outline" onClick={() => setLocation("/devices")}>
                {tr("go_devices")}
              </Button>
            </div>
          </CardContent>
        </Card>
      </section>
    );
  }

  const renderServerBlock = (role: "A" | "B", title: string) => {
    const d = role === "A" ? draft.a : draft.b;
    const addrErr = fieldErrorFor(role, "address");
    const loginErr = fieldErrorFor(role, "login");
    const portErr = fieldErrorFor(role, "port");
    const cfgErr = role === "A" ? fieldErrorFor("A", "ssh_config") : "";

    return (
      <div className="flex flex-col gap-3.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span
              className={cn(
                "h-2.5 w-2.5 rounded-full shrink-0",
                role === "A" ? "bg-primary" : "bg-secondary-accent",
              )}
            />
            <h3 className="text-sm font-semibold m-0">{title}</h3>
          </div>
          <Button
            variant="link"
            size="sm"
            onClick={() => setPasteOpen((prev) => ({ ...prev, [role]: !prev[role] }))}
          >
            {tr("paste_toggle")}
          </Button>
        </div>

        {pasteOpen[role] && (
          <div className="rounded-xl border border-border bg-muted/50 p-3 flex flex-col gap-2">
            <Textarea
              rows={3}
              value={pasteText[role]}
              onChange={(e) => setPasteText((prev) => ({ ...prev, [role]: e.target.value }))}
              placeholder={tr("paste_ph")}
            />
            <div>
              <Button size="sm" variant="default" onClick={() => void applyPaste(role)}>
                {tr("paste_apply")}
              </Button>
            </div>
          </div>
        )}

        <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
          <div className="flex flex-col gap-1.5">
            <Label>{tr("field_address")}</Label>
            <Input
              error={Boolean(addrErr)}
              value={d.address}
              onChange={(e) => updateServer(role, { address: e.target.value })}
              placeholder={tr("field_address_ph")}
            />
            {addrErr && <div className="text-xs text-destructive">{addrErr}</div>}
          </div>

          <div className="flex flex-col gap-1.5">
            <Label>{tr("field_password")}</Label>
            <PasswordInput
              value={d.password}
              onChange={(e) => updateServer(role, { password: e.target.value })}
              placeholder={tr("field_password_ph")}
              toggleLabel={tr("show_pass")}
            />
          </div>
        </div>

        <Disclosure
          summary={tr("advanced_ssh")}
          open={Boolean(loginErr || portErr || cfgErr)}
        >
          <div className="flex flex-col gap-3">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-[2fr_1fr]">
              <div className="flex flex-col gap-1.5">
                <Label>{tr("field_login")}</Label>
                <Input
                  error={Boolean(loginErr)}
                  value={d.login}
                  onChange={(e) => updateServer(role, { login: e.target.value })}
                />
                {loginErr && <div className="text-xs text-destructive">{loginErr}</div>}
              </div>

              <div className="flex flex-col gap-1.5">
                <Label>{tr("field_port")}</Label>
                <Input
                  error={Boolean(portErr)}
                  value={d.port}
                  onChange={(e) => updateServer(role, { port: e.target.value })}
                />
                {portErr && <div className="text-xs text-destructive">{portErr}</div>}
              </div>
            </div>

            {role === "A" && (
              <div className="flex flex-col gap-1.5">
                <Label>{tr("field_ssh_config")}</Label>
                <Input
                  error={Boolean(cfgErr)}
                  value={draft.ssh_config}
                  onChange={(e) => setDraft((prev) => ({ ...prev, ssh_config: e.target.value }))}
                />
                {cfgErr && <div className="text-xs text-destructive">{cfgErr}</div>}
              </div>
            )}
          </div>
        </Disclosure>
      </div>
    );
  };

  return (
    <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
      <Card className={cn(flash && "ring-2 ring-primary/40 transition-shadow")}>
        <CardContent className="flex flex-col gap-5">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <div className="text-xs font-semibold uppercase tracking-wider text-primary mb-1">
                {stepCaptionMap.form}
              </div>
              <h1 className="text-xl font-semibold tracking-tight m-0">{tr("setup_title")}</h1>
              <p className="text-sm text-muted-foreground mt-1 m-0">{tr("setup_sub")}</p>
            </div>
            <Button
              variant="secondary"
              size="sm"
              className="shrink-0"
              onClick={() => setGuideOpen(true)}
            >
              <BookOpen className="h-4 w-4 text-primary" />
              <span>{tr("setup_guide_btn")}</span>
            </Button>
          </div>

          <FriendlyErrorAlert error={error} />

          <div className="flex flex-col gap-5">
            {renderServerBlock("A", tr("server_a_title"))}
            <hr className="border-0 border-t border-border m-0" />
            {renderServerBlock("B", tr("server_b_title"))}
          </div>

          <Disclosure summary={tr("sni_title")} open={fieldErrorFor("A", "sni") ? true : undefined}>
            <Label htmlFor="setup-sni">{tr("sni_field")}</Label>
            <Input id="setup-sni" value={draft.sni ?? defaultSni} autoCapitalize="none" spellCheck={false}
              error={Boolean(fieldErrorFor("A", "sni"))} aria-describedby="sni-help"
              onChange={(e) => setDraft(prev => ({ ...prev, sni: e.target.value }))} />
            <p id="sni-help" className="text-xs text-muted-foreground mt-1">{fieldErrorFor("A", "sni") || tr("sni_hint")}</p>
          </Disclosure>

          <div className="flex items-center justify-between gap-4 rounded-xl border border-border bg-muted/40 px-4 py-3">
            <div className="flex flex-col gap-0.5">
              <strong className="text-sm font-medium text-foreground">
                {tr("enroll_key_label")}
              </strong>
              <span className="text-xs text-muted-foreground">{tr("enroll_key_hint")}</span>
            </div>
            <Switch
              checked={draft.enroll_key}
              onCheckedChange={(checked) => setDraft((prev) => ({ ...prev, enroll_key: checked }))}
              label={tr("enroll_key_label")}
            />
          </div>

          <CardFooter>
            <Button
              variant="outline"
              onClick={() => setLocation(configured ? "/settings" : "/welcome")}
            >
              {tr("back")}
            </Button>
            <Button variant="default" onClick={() => void startPreflight()}>
              {tr("setup_check_btn")}
            </Button>
          </CardFooter>
        </CardContent>
      </Card>
      <VpsGuideModal open={guideOpen} onClose={() => setGuideOpen(false)} />
    </section>
  );
}
