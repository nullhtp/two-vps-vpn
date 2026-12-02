export type Language = "ru" | "en";
export type ThemeMode = "auto" | "light" | "dark";
export type Group = "direct" | "original";

export interface HostsPublic {
  a_address: string;
  a_login: string;
  a_port: number | null;
  b_address: string;
  b_login: string;
  b_port: number | null;
  ssh_config: string | null;
}

export interface TunnelSnapshot {
  checked: boolean;
  verified: boolean;
  at: number | null;
  last_verified: number | null;
  summary: string;
  details: string;
}

export interface StateResponse {
  csrf_token: string;
  language: Language;
  configured: boolean;
  group: Group;
  hosts: HostsPublic | null;
  tunnel: TunnelSnapshot | null;
  owner_available: boolean;
  app_key_enrolled: boolean;
}

export interface DeviceItem {
  id: string;
  name: string;
  owner: boolean;
  local_available: boolean;
  seen: number | null;
  duplicate_source?: "local" | "gateway" | null;
}

export interface QrBundle {
  share_link: string;
  chunks: string[];
}

export interface FriendlyError {
  server?: string;
  title?: string;
  error?: string;
  message?: string;
  hint?: string;
  details?: string;
}

export interface FieldError {
  server: "A" | "B";
  field: string;
  message: string;
}

export interface AuthPrompt {
  promptId: string;
  role: "A" | "B";
  host: string;
  kind: "host_key" | "password" | "passphrase" | "sudo";
  fingerprint: string;
  rawPrompt: string;
}

export interface PreflightPlan {
  a_ip: string;
  b_ip: string;
  ports: {
    a_tcp: number;
    a_udp: number;
    b_tcp: number;
    b_udp: number;
    relay_tcp: number;
    relay_udp: number;
    transit: number;
  };
}

export interface ServerDraft {
  address: string;
  login: string;
  port: string;
  password: string;
}

export interface SetupDraft {
  a: ServerDraft;
  b: ServerDraft;
  ssh_config: string;
  enroll_key: boolean;
}

export interface InstallDoneInfo {
  verified: boolean;
  suggested_device?: string;
}

export interface RouteResult {
  destination: string;
  summary: string;
  exit_kind?: "russia" | "abroad" | string;
  rows?: Array<{ ip: string; exit?: string }>;
}

export interface BackupPair {
  id: string;
  a_ip: string;
  b_ip: string;
}

export interface BatchIssuedItem {
  id: string;
  name: string;
}

export interface HandshakeState {
  opId: string | null;
  status: "waiting" | "connected" | "timeout" | "error" | null;
  message: string;
}

export interface ToastMessage {
  id: number;
  text: string;
}
