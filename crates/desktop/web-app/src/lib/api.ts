import type { AuthPrompt, FriendlyError } from "./types";

export async function apiFetch(
  method: string,
  path: string,
  csrfToken: string,
  body?: unknown,
): Promise<Response> {
  const headers: Record<string, string> = {};
  if (method !== "GET" && csrfToken) {
    headers["X-VPN-Token"] = csrfToken;
  }
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
  }
  return fetch(path, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
    credentials: "same-origin",
  });
}

export class ApiError extends Error {
  status: number;
  data: FriendlyError & {
    field_errors?: Array<{ server: "A" | "B"; field: string; message: string }>;
    duplicate?: boolean;
    name?: string;
    existing_id?: string;
  };

  constructor(status: number, data: ApiError["data"]) {
    super(data?.title || data?.error || `HTTP ${status}`);
    this.status = status;
    this.data = data;
  }
}

export async function apiJson<T = unknown>(
  method: string,
  path: string,
  csrfToken: string,
  body?: unknown,
): Promise<T> {
  const resp = await apiFetch(method, path, csrfToken, body);
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    throw new ApiError(resp.status, data);
  }
  return data as T;
}

export interface ProgressPayload {
  stage: string;
  label: string;
  sent?: number;
  total?: number;
}

export interface OperationHandlers<T = Record<string, unknown>> {
  onProgress?: (payload: ProgressPayload) => void;
  onAuthPrompt?: (prompt: AuthPrompt) => void;
  onDone?: (data: T) => void | Promise<void>;
  onError?: (err: FriendlyError) => void | Promise<void>;
}

export function openOperationStream<T = Record<string, unknown>>(
  opId: string,
  handlers: OperationHandlers<T>,
): EventSource {
  const es = new EventSource(`/api/events/${encodeURIComponent(opId)}`);

  es.addEventListener("progress", (e) => {
    const payload = JSON.parse((e as MessageEvent).data) as ProgressPayload;
    handlers.onProgress?.(payload);
  });

  es.addEventListener("auth_prompt", (e) => {
    const p = JSON.parse((e as MessageEvent).data) as {
      prompt_id: string;
      role: "A" | "B";
      host: string;
      kind: AuthPrompt["kind"];
      fingerprint?: string;
      raw_prompt?: string;
    };
    handlers.onAuthPrompt?.({
      promptId: p.prompt_id,
      role: p.role,
      host: p.host,
      kind: p.kind,
      fingerprint: p.fingerprint || "",
      rawPrompt: p.raw_prompt || "",
    });
  });

  es.addEventListener("done", (e) => {
    const payload = JSON.parse((e as MessageEvent).data) as { data: T };
    es.close();
    void handlers.onDone?.(payload.data);
  });

  es.addEventListener("error", (e) => {
    const me = e as MessageEvent;
    if (me.data) {
      const payload = JSON.parse(me.data) as { error: FriendlyError };
      es.close();
      void handlers.onError?.(payload.error);
    } else if (es.readyState === EventSource.CLOSED) {
      es.close();
    }
  });

  return es;
}

export function openHandshakeStream(
  opId: string,
  handlers: {
    onHandshake?: (payload: { status: "connected" | "timeout" | "error"; message: string }) => void;
    onAuthPrompt?: (prompt: AuthPrompt) => void;
    onError?: (err: FriendlyError) => void;
  },
): EventSource {
  const es = new EventSource(`/api/events/${encodeURIComponent(opId)}`);

  es.addEventListener("handshake", (e) => {
    const p = JSON.parse((e as MessageEvent).data) as {
      status: "connected" | "timeout" | "error";
      message: string;
    };
    es.close();
    handlers.onHandshake?.(p);
  });

  es.addEventListener("auth_prompt", (e) => {
    const p = JSON.parse((e as MessageEvent).data) as {
      prompt_id: string;
      role: "A" | "B";
      host: string;
      kind: AuthPrompt["kind"];
      fingerprint?: string;
      raw_prompt?: string;
    };
    handlers.onAuthPrompt?.({
      promptId: p.prompt_id,
      role: p.role,
      host: p.host,
      kind: p.kind,
      fingerprint: p.fingerprint || "",
      rawPrompt: p.raw_prompt || "",
    });
  });

  es.addEventListener("error", (e) => {
    const me = e as MessageEvent;
    if (me.data) {
      const payload = JSON.parse(me.data) as { error: FriendlyError };
      es.close();
      handlers.onError?.(payload.error);
    } else if (es.readyState === EventSource.CLOSED) {
      es.close();
    }
  });

  return es;
}

export function openHeartbeatStream(onClosedCheck?: () => boolean): EventSource {
  const es = new EventSource("/api/heartbeat");
  es.addEventListener("error", () => {
    if (onClosedCheck?.()) {
      es.close();
    }
  });
  return es;
}
