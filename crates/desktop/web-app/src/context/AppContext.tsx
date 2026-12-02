import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { useLocation } from "wouter";
import {
  apiFetch,
  apiJson,
  openHandshakeStream,
  openHeartbeatStream,
  openOperationStream,
  type OperationHandlers,
} from "@/lib/api";
import { type DictKey, t, tList } from "@/lib/i18n";
import type {
  AuthPrompt,
  DeviceItem,
  FriendlyError,
  Group,
  HandshakeState,
  HostsPublic,
  Language,
  QrBundle,
  StateResponse,
  ServerVersions,
  XrayQr,
  ThemeMode,
  ToastMessage,
  TunnelSnapshot,
} from "@/lib/types";

const THEME_KEY = "vpn-access-theme";

function loadSavedTheme(): ThemeMode {
  try {
    const val = localStorage.getItem(THEME_KEY);
    return val === "light" || val === "dark" ? val : "auto";
  } catch {
    return "auto";
  }
}

function applyThemeToDocument(theme: ThemeMode) {
  const root = document.documentElement;
  if (theme === "light" || theme === "dark") {
    root.dataset.theme = theme;
  } else {
    delete root.dataset.theme;
  }
  try {
    if (theme === "auto") localStorage.removeItem(THEME_KEY);
    else localStorage.setItem(THEME_KEY, theme);
  } catch {
    // Ignore storage errors in restricted contexts
  }
}

interface AppContextValue {
  booting: boolean;
  bootError: string | null;
  closed: boolean;
  csrfToken: string;
  lang: Language;
  theme: ThemeMode;
  configured: boolean;
  group: Group;
  hosts: HostsPublic | null;
  tunnel: TunnelSnapshot | null;
  ownerAvailable: boolean;
  appKeyEnrolled: boolean;
  versions: ServerVersions;
  groupCounts: Record<Group, number>;
  dns: string;
  defaultSni: string;
  selectedXray: XrayQr | null;
  syncProgress: string;

  devices: DeviceItem[];
  gatewaySynced: boolean;
  selectedDeviceId: string | null;
  selectedQr: QrBundle | null;
  selectedMessengerText: string;
  ownerFiles: string[];
  refreshBusy: boolean;

  authPrompt: AuthPrompt | null;
  handshake: HandshakeState;
  healthBusy: boolean;
  healthError: FriendlyError | null;
  toasts: ToastMessage[];
  pendingAddDeviceName: string | null;
  setPendingAddDeviceName: (name: string | null) => void;

  tr: (key: DictKey, vars?: Record<string, string | number>) => string;
  trList: (key: "checklist_items" | "quick_device_names") => readonly string[];
  toast: (text: string) => void;

  loadState: (preserveRoute?: boolean) => Promise<StateResponse>;
  loadDevices: () => Promise<void>;
  selectDevice: (id: string) => Promise<void>;
  setLanguage: (lang: Language) => Promise<void>;
  setGroup: (group: Group) => Promise<void>;
  setTheme: (theme: ThemeMode) => void;
  cycleTheme: () => void;
  runHealthCheck: () => Promise<boolean>;
  refreshDevices: (silent?: boolean) => Promise<void>;
  startHandshakeWatch: (deviceId: string) => Promise<void>;
  stopHandshakeWatch: (sendCancel?: boolean) => void;
  respondAuthPrompt: (body: { trust?: boolean; value?: string; cancel?: boolean }) => Promise<void>;
  shutdown: () => Promise<void>;
  openOperation: <T = Record<string, unknown>>(opId: string, handlers: OperationHandlers<T>) => void;
  closeActiveOp: () => void;
  setTunnel: (tunnel: TunnelSnapshot | null) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider({ children }: { children: ReactNode }) {
  const [location, setLocation] = useLocation();
  const [booting, setBooting] = useState(true);
  const [bootError, setBootError] = useState<string | null>(null);
  const [closed, setClosed] = useState(false);

  const [csrfToken, setCsrfToken] = useState("");
  const [lang, setLang] = useState<Language>("ru");
  const [theme, setThemeState] = useState<ThemeMode>(() => loadSavedTheme());
  const [configured, setConfigured] = useState(false);
  const [group, setGroupState] = useState<Group>("direct");
  const [hosts, setHosts] = useState<HostsPublic | null>(null);
  const [tunnel, setTunnel] = useState<TunnelSnapshot | null>(null);
  const [ownerAvailable, setOwnerAvailable] = useState(false);
  const [appKeyEnrolled, setAppKeyEnrolled] = useState(false);

  const [versions, setVersions] = useState<ServerVersions>({ a: null, b: null, bundled: "" });
  const [groupCounts, setGroupCounts] = useState<Record<Group, number>>({ direct: 0, original: 0 });
  const [dns, setDns] = useState("1.1.1.1, 8.8.8.8");
  const [defaultSni, setDefaultSni] = useState("www.wikipedia.org");
  const [selectedXray, setSelectedXray] = useState<XrayQr | null>(null);
  const [syncProgress, setSyncProgress] = useState("");
  const detailsGeneration = useRef(0);
  const listGeneration = useRef(0);
  const devicesRef = useRef<DeviceItem[]>([]);
  const syncStream = useRef<EventSource | null>(null);
  const [devices, setDevices] = useState<DeviceItem[]>([]);
  const [gatewaySynced, setGatewaySynced] = useState(false);
  const [selectedDeviceId, setSelectedDeviceId] = useState<string | null>(null);
  const [selectedQr, setSelectedQr] = useState<QrBundle | null>(null);
  const [selectedMessengerText, setSelectedMessengerText] = useState("");
  const [ownerFiles, setOwnerFiles] = useState<string[]>([]);
  const [refreshBusy, setRefreshBusy] = useState(false);

  const [authPrompt, setAuthPrompt] = useState<AuthPrompt | null>(null);
  const [handshake, setHandshake] = useState<HandshakeState>({
    opId: null,
    status: null,
    message: "",
  });
  const [healthBusy, setHealthBusy] = useState(false);
  const [healthError, setHealthError] = useState<FriendlyError | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [pendingAddDeviceName, setPendingAddDeviceName] = useState<string | null>(null);

  const csrfRef = useRef("");
  const selectedIdRef = useRef<string | null>(null);
  const activeOpRef = useRef<{ id: string | null; es: EventSource | null }>({ id: null, es: null });
  const handshakeRef = useRef<{ opId: string | null; es: EventSource | null }>({
    opId: null,
    es: null,
  });
  const toastSeqRef = useRef(1);
  const closedRef = useRef(false);

  useEffect(() => {
    applyThemeToDocument(theme);
  }, [theme]);

  useEffect(() => {
    csrfRef.current = csrfToken;
  }, [csrfToken]);

  useEffect(() => {
    selectedIdRef.current = selectedDeviceId;
  }, [selectedDeviceId]);

  const tr = useCallback(
    (key: DictKey, vars?: Record<string, string | number>) => t(lang, key, vars),
    [lang],
  );

  const trList = useCallback(
    (key: "checklist_items" | "quick_device_names") => tList(lang, key),
    [lang],
  );

  const toast = useCallback((text: string) => {
    const id = toastSeqRef.current++;
    setToasts((prev) => [...prev, { id, text }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 3000);
  }, []);

  const closeActiveOp = useCallback(() => {
    if (activeOpRef.current.es) {
      activeOpRef.current.es.close();
      activeOpRef.current.es = null;
    }
    activeOpRef.current.id = null;
  }, []);

  const stopHandshakeWatch = useCallback((sendCancel = true) => {
    if (handshakeRef.current.es) {
      handshakeRef.current.es.close();
      handshakeRef.current.es = null;
    }
    const opId = handshakeRef.current.opId;
    handshakeRef.current.opId = null;
    if (sendCancel && opId) {
      void apiFetch("POST", `/api/events/${encodeURIComponent(opId)}/cancel`, csrfRef.current, {}).catch(
        () => {},
      );
    }
  }, []);

  const loadSelectedDeviceDetails = useCallback(
    async (list: DeviceItem[], targetId: string | null) => {
      const generation = ++detailsGeneration.current;
      setSelectedXray(null);
      setSelectedQr(null);
      setSelectedMessengerText("");
      setOwnerFiles([]);
      const dev = list.find((d) => d.id === targetId);
      if (!dev) return;
      if (dev.owner && dev.local_available) {
        const [files, profile] = await Promise.all([
          apiJson<{ files: string[] }>("GET", "/api/owner/files", csrfRef.current),
          apiJson<{ qr: QrBundle | null; xray: XrayQr | null }>("GET", "/api/owner/qr", csrfRef.current).catch(() => null),
        ]);
        if (generation !== detailsGeneration.current) return;
        setOwnerFiles(files.files || []);
        setSelectedQr(profile?.qr ?? null);
        setSelectedXray(profile?.xray ?? null);
      } else if (!dev.owner && dev.local_available) {
        const res = await apiJson<{ qr: QrBundle; xray: XrayQr | null; messenger_text: string }>(
          "GET", `/api/devices/${encodeURIComponent(dev.id)}/qr`, csrfRef.current,
        );
        if (generation !== detailsGeneration.current) return;
        setSelectedQr(res.qr);
        setSelectedXray(res.xray);
        setSelectedMessengerText(res.messenger_text || "");
      }
    },
    [],
  );

  const loadDevices = useCallback(async () => {
    const generation = ++listGeneration.current;
    const data = await apiJson<{
      devices: DeviceItem[];
      gateway_synced: boolean;
      group?: Group;
    }>("GET", "/api/devices", csrfRef.current);
    if (generation !== listGeneration.current) return;
    const list = data.devices || [];
    devicesRef.current = list;
    setDevices(list);
    if (data.group) setGroupCounts(prev => ({ ...prev, [data.group!]: list.filter(d => !d.owner && d.local_available).length }));
    setGatewaySynced(Boolean(data.gateway_synced));
    if (data.group) setGroupState(data.group);

    let nextId = selectedIdRef.current;
    if (!nextId || !list.some((d) => d.id === nextId)) {
      const firstGuest = list.find((d) => !d.owner);
      nextId = (firstGuest || list[0])?.id || null;
      setSelectedDeviceId(nextId);
      selectedIdRef.current = nextId;
    }
    await loadSelectedDeviceDetails(list, nextId);
  }, [loadSelectedDeviceDetails]);

  const loadState = useCallback(
    async (preserveRoute = false) => {
      const data = await apiJson<StateResponse>("GET", "/api/state", csrfRef.current);
      csrfRef.current = data.csrf_token;
      setCsrfToken(data.csrf_token);
      setLang(data.language || "ru");
      setConfigured(Boolean(data.configured));
      setGroupState(data.group || "direct");
      setHosts(data.hosts || null);
      setTunnel(data.tunnel || null);
      setOwnerAvailable(Boolean(data.owner_available));
      setAppKeyEnrolled(Boolean(data.app_key_enrolled));
      setVersions(data.versions);
      setGroupCounts(data.group_counts);
      setDns(data.dns);
      setDefaultSni(data.default_sni);
      document.documentElement.lang = data.language === "ru" ? "ru" : "en";

      if (data.configured) {
        await loadDevices();
      }
      if (!preserveRoute) {
        setLocation(data.configured ? "/devices" : "/welcome", { replace: true });
      }
      return data;
    },
    [loadDevices, setLocation],
  );

  const openOperation = useCallback(
    <T = Record<string, unknown>>(opId: string, handlers: OperationHandlers<T>) => {
      closeActiveOp();
      const es = openOperationStream<T>(opId, {
        onProgress: handlers.onProgress,
        onAuthPrompt: (prompt) => {
          setAuthPrompt(prompt);
          handlers.onAuthPrompt?.(prompt);
        },
        onDone: async (data) => {
          setAuthPrompt(null);
          closeActiveOp();
          await handlers.onDone?.(data);
        },
        onError: async (err) => {
          setAuthPrompt(null);
          closeActiveOp();
          await handlers.onError?.(err);
        },
      });
      activeOpRef.current = { id: opId, es };
    },
    [closeActiveOp],
  );

  const selectDevice = useCallback(
    async (id: string) => {
      stopHandshakeWatch(true);
      setHandshake({ opId: null, status: null, message: "" });
      setSelectedDeviceId(id);
      selectedIdRef.current = id;
      await loadSelectedDeviceDetails(devicesRef.current, id);
    },
    [loadSelectedDeviceDetails, stopHandshakeWatch],
  );

  const setLanguage = useCallback(
    async (next: Language) => {
      await apiJson("POST", "/api/language", csrfRef.current, { language: next });
      await loadState(true);
    },
    [loadState],
  );

  const setGroup = useCallback(
    async (next: Group) => {
      await apiJson("POST", "/api/group", csrfRef.current, { group: next });
      stopHandshakeWatch(true);
      selectedIdRef.current = null;
      setGroupState(next);
      await loadDevices();
      toast(t(lang, "group_updated"));
    },
    [lang, loadDevices, toast, stopHandshakeWatch],
  );

  const setTheme = useCallback((next: ThemeMode) => {
    setThemeState(next);
  }, []);

  const cycleTheme = useCallback(() => {
    setThemeState((prev) => {
      const order: ThemeMode[] = ["auto", "light", "dark"];
      return order[(order.indexOf(prev) + 1) % order.length];
    });
  }, []);

  const runHealthCheck = useCallback(async (): Promise<boolean> => {
    setHealthBusy(true);
    setHealthError(null);
    return new Promise<boolean>((resolve) => {
      apiJson<{ op_id: string }>("POST", "/api/health/check", csrfRef.current, {})
        .then((res) => {
          openOperation<{ tunnel: TunnelSnapshot; versions: ServerVersions }>(res.op_id, {
            onDone: (data) => {
              setHealthBusy(false);
              setTunnel(data.tunnel);
              setVersions(data.versions);
              resolve(Boolean(data.tunnel?.verified));
            },
            onError: async (err) => {
              setHealthBusy(false);
              setHealthError(err);
              await loadState(true).catch(() => {});
              resolve(false);
            },
          });
        })
        .catch((err) => {
          setHealthBusy(false);
          setHealthError(err?.data || { title: "Error" });
          resolve(false);
        });
    });
  }, [loadState, openOperation]);

  const refreshDevices = useCallback(async (silent = false) => {
    if (!silent) { setRefreshBusy(true); setSyncProgress(""); }
    try {
      const res = await apiJson<{ op_id?: string }>("POST", "/api/sync", csrfRef.current, { silent });
      if (!res.op_id) { if (!silent) setRefreshBusy(false); return; }
      const handlers: OperationHandlers<{ skipped?: boolean }> = {
        onProgress: (p) => { if (!silent) setSyncProgress(p.label); },
        onDone: async (data) => {
          if (!silent) { setRefreshBusy(false); setSyncProgress(""); }
          if (!data.skipped) await loadState(true);
        },
        onError: async (err) => {
          if (!silent) {
            setRefreshBusy(false); setSyncProgress(""); toast(err.title || "Error");
            await loadState(true);
          }
        },
      };
      if (silent) {
        syncStream.current?.close();
        syncStream.current = openOperationStream(res.op_id, handlers);
      } else {
        openOperation(res.op_id, handlers);
      }
    } catch (err) {
      if (!silent) {
        setRefreshBusy(false);
        toast((err as { data?: FriendlyError }).data?.title || "Error");
      }
    }
  }, [loadState, openOperation, toast]);

  const startHandshakeWatch = useCallback(
    async (deviceId: string) => {
      stopHandshakeWatch(true);
      setHandshake({
        opId: null,
        status: "waiting",
        message: t(lang, "watch_waiting"),
      });
      try {
        const res = await apiJson<{ op_id: string }>(
          "POST",
          `/api/devices/${encodeURIComponent(deviceId)}/handshake`,
          csrfRef.current,
          {},
        );
        const es = openHandshakeStream(res.op_id, {
          onHandshake: (p) => {
            setHandshake({ opId: null, status: p.status, message: p.message });
            handshakeRef.current = { opId: null, es: null };
            if (p.status === "connected") {
              void loadDevices().catch(() => {});
            }
          },
          onAuthPrompt: (prompt) => {
            setAuthPrompt(prompt);
          },
          onError: (err) => {
            setHandshake({
              opId: null,
              status: "error",
              message: err?.message || "Error",
            });
            handshakeRef.current = { opId: null, es: null };
          },
        });
        handshakeRef.current = { opId: res.op_id, es };
        setHandshake((prev) => ({ ...prev, opId: res.op_id }));
      } catch (err) {
        const e = err as { data?: { error?: string } };
        setHandshake({
          opId: null,
          status: "error",
          message: e?.data?.error || "Error",
        });
      }
    },
    [lang, loadDevices, stopHandshakeWatch],
  );

  const respondAuthPrompt = useCallback(
    async (body: { trust?: boolean; value?: string; cancel?: boolean }) => {
      if (!authPrompt) return;
      const promptId = authPrompt.promptId;
      setAuthPrompt(null);
      await apiFetch("POST", `/api/auth/${encodeURIComponent(promptId)}`, csrfRef.current, body).catch(
        () => {},
      );
    },
    [authPrompt],
  );

  const shutdown = useCallback(async () => {
    stopHandshakeWatch(true);
    closeActiveOp();
    closedRef.current = true;
    await apiFetch("POST", "/api/shutdown", csrfRef.current, {}).catch(() => {});
    setClosed(true);
    setLocation("/closed", { replace: true });
  }, [closeActiveOp, setLocation, stopHandshakeWatch]);

  useEffect(() => {
    let cancelled = false;
    let hb: EventSource | null = null;

    loadState(location !== "/")
      .then((state) => {
        if (cancelled) return;
        setBooting(false);
        if (state.configured && state.app_key_enrolled) void refreshDevices(true);
        hb = openHeartbeatStream(() => closedRef.current);
      })
      .catch((err) => {
        if (cancelled) return;
        setBootError(err?.data?.error || err?.message || "Failed to load VPN Access");
        setBooting(false);
      });

    return () => {
      cancelled = true;
      hb?.close();
      syncStream.current?.close();
    };
    // Boot once on mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <AppContext.Provider
      value={{
        booting,
        bootError,
        closed,
        csrfToken,
        lang,
        theme,
        configured,
        group,
        hosts,
        tunnel,
        ownerAvailable,
        appKeyEnrolled,
        versions, groupCounts, dns, defaultSni, selectedXray, syncProgress,
        devices,
        gatewaySynced,
        selectedDeviceId,
        selectedQr,
        selectedMessengerText,
        ownerFiles,
        refreshBusy,
        authPrompt,
        handshake,
        healthBusy,
        healthError,
        toasts,
        pendingAddDeviceName,
        setPendingAddDeviceName,
        tr,
        trList,
        toast,
        loadState,
        loadDevices,
        selectDevice,
        setLanguage,
        setGroup,
        setTheme,
        cycleTheme,
        runHealthCheck,
        refreshDevices,
        startHandshakeWatch,
        stopHandshakeWatch,
        respondAuthPrompt,
        shutdown,
        openOperation,
        closeActiveOp,
        setTunnel,
      }}
    >
      {children}
    </AppContext.Provider>
  );
}

export function useApp() {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("useApp must be used inside AppProvider");
  return ctx;
}
