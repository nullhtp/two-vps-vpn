# Design

## Context

`VPNAccess` ships as a single native binary per OS/architecture (`crates/desktop`) bundling embedded React frontend assets (`crates/desktop/web/`, built from `crates/desktop/web-app/`), paired with a Linux x86-64 container image (`VPN-Node-linux-x64.tar.gz`) running `vpn-node` (`crates/node`), `amneziawg-go`, `xray`, `nginx`, and `nftables`.

Key existing constraints from the codebase:
- **Zero Node.js in CI and zero new Cargo dependencies**: The Rust workspace builds all 6 desktop targets directly from committed `crates/desktop/web/` assets (`crates/desktop/src/web/assets.rs`). Any ZIP archive creation or QR generation must use existing workspace dependencies (`flate2`, `qrcode`, `sha2`).
- **Strict deployment manifest parity**: `crates/platform/resources/session.sh` (`stage`) and `Stack::rollback` (`crates/application/src/lib.rs`) enforce exact equality between local `deployment.json` and the server's `stored-plan`. Modifying `Deployment` for desktop-only preferences like client DNS would break parity checks.
- **Explicit backup allowlist**: `crates/platform/src/backup.rs` enforces an allowlist (`allowed`) and per-file sanitization (`sanitized`) for `.tvpn` archives. New persisted state files (`Xray.txt`, `dns.json`) must be added to `backup.rs` to survive backup/restore.
- **Backward compatibility with older nodes**: Updated desktop binaries may manage VPS pairs still running `vpn-node` v2.2.0 until the operator triggers a server update.

See `proposal.md` for motivation and `specs/*/spec.md` for behavioral contracts.

## Goals / Non-Goals

**Goals:**
- Support per-guest revocable VLESS/REALITY/XHTTP credentials in `vpn-node` and desktop storage/UI while remaining compatible with older `vpn-node` instances.
- Surface existing backend features (alerts, server versions/updates, rollback, custom SNI, Debian auto-Docker) and streamline everyday workflows (`vpn://` copy, Owner QR codes, gateway-only reissue, batch ZIP export, traffic stats, unified/silent sync, preflight reuse, client DNS).
- Keep all existing CLI subcommands, TUI flows, and strict CSP (`default-src 'self'` / `default-src 'none'` on HTML cards) intact.

**Non-Goals:**
- Adding new Cargo crates (such as `zip`) or Node.js build steps in CI.
- Building ARM64 container images (`VPN-Node-linux-arm64`) or changing per-domain nftables routing rules.
- Mutating `Deployment` / `deployment.json` on the servers when changing client DNS.

## Decisions

### 1. Store client DNS per pair in `<pair_root>/dns.json` instead of `Deployment`
- **Choice**: Persist custom client DNS settings in `<pair_root>/dns.json` (next to `group.json` and `deployment.json`), validated as 1-3 IPv4 addresses formatted as a comma-separated string (defaulting to `"1.1.1.1, 8.8.8.8"`).
- **Rationale**: `session.sh` `stage` compares `deployment.json` byte-for-byte (`cmp -s`), and `Stack::rollback_with_prompt` requires `stored-plan == deployment`. Keeping DNS out of `Deployment` lets operators change DNS at any time without triggering server re-staging or breaking rollback.
- **Alternatives**: Adding an optional `dns` field to `Deployment` (rejected because changing DNS would invalidate `stored-plan` equality on already-deployed servers).

### 2. Per-guest Xray UUIDs in `devices.json` + non-disruptive `reload-xray`
- **Choice**:
  - Extend `Peer` in `crates/node/src/peers.rs` with `#[serde(default)] uuid: Option<String>`. Assign `keys::uuid()?` in `peers::issue` when missing (including lazily populating existing guests if re-issued) and omit `uuid` on `peers::revoke` when the peer is removed.
  - Refactor `Identity::xray` in `crates/node/src/identity.rs` to `Identity::xray_config(&self, cfg: &NodeConfig, guest_uuids: &[&str])`, rendering `"clients"` with the owner `self.uuid` plus all active guest UUIDs. Regenerate `/etc/vpn-xray/config.json` atomically in `identity::initialize`, `peers::recover`, `peers::issue`, and `peers::revoke`.
  - Populate `Access.reality` in `peers::issue` for guests as well as Owner (`Some(id.reality_for(uuid))`, sharing `reality_public`, `sid`, `path`, with the peer's individual `uuid`).
  - Add a `reload-xray` opcode in `crates/platform/resources/session.sh` (`owned && compose restart xray`). Invoke `reload-xray` from `crates/application/src/access.rs` after issuing or revoking a guest when Xray credentials apply, ignoring `Unsupported` errors if talking to an older remote script/node.
- **Rationale**: Each guest gets an independently revocable VLESS credential on the exact same port/SNI/XHTTP path as Owner, and restarting only the `xray` container takes ~1s without touching `gateway` or interrupting AmneziaWG tunnels (`va-users`/`va-link`).
- **Alternatives**: Running an Xray gRPC API sidecar for hot peer mutation (rejected to avoid extra open ports, attack surface, and complexity inside the hardened container).

### 3. Desktop `Xray.txt` persistence and `backup.rs` allowlist update
- **Choice**:
  - In `crates/application/src/access.rs`, when `grant.reality` is returned for a guest, compute the `vless://` URI with `profile::reality_link(&format!("{ip}:{tcp}"), p.server_name(g.gateway()), &reality_val, name.as_str())` and save it to `guests/<key_id>/Xray.txt`, removing `Xray.txt` on `revoke_with_prompt`.
  - Update `crates/platform/src/backup.rs` (`allowed` and `sanitized`) to permit `dns.json` under `containers/<pair>/` and `Xray.txt` under `containers/<pair>/<group>/guests/<id>/`, validating `dns.json` as valid IPv4 list JSON and `Xray.txt` as a single `vless://` line.
- **Rationale**: Preserves guest Xray profiles across computer migrations automatically inside `.tvpn` encrypted backups without changing the archive envelope format.

### 4. Pure-Rust uncompressed ZIP builder using `flate2::Crc`
- **Choice**: Implement a minimal pure-Rust ZIP writer in `crates/platform/src/sharing.rs` using `STORE` (method 0) and `flate2::Crc` (already in `Cargo.toml` workspace dependencies).
- **Rationale**: `.conf`, `.txt`, and `.html` payloads for a batch of devices are small text files; uncompressed ZIP keeps the implementation ~80 lines of safe Rust with zero external crates and instant generation.
- **Alternatives**: Adding the `zip` crate to `Cargo.toml` (rejected to avoid increasing binary size and supply-chain footprint).

### 5. Traffic counters via `awg show va-users dump` and backward-compatible DTOs
- **Choice**:
  - Update `crates/node/src/peers.rs` (`devices`) to invoke `awg show va-users dump`, skipping the first header line and parsing tab-separated peer columns (`[0]` public key, `[4]` latest handshake epoch, `[5]` `rx_bytes`, `[6]` `tx_bytes`).
  - Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub rx_bytes: Option<u64>` and `tx_bytes: Option<u64>` to `Device` in `crates/domain/src/deployment.rs` and `DeviceDto` in `crates/desktop/src/web/api.rs`.
- **Rationale**: `awg show <iface> dump` returns handshakes and byte counters in a single process invocation, and `#[serde(default)]` preserves deserialization with older `vpn-node` JSON outputs.

### 6. Web API extensions, `PendingPreflight` connection reuse, and silent startup sync
- **Choice**:
  - Replace `WebApp::pending_plan: RwLock<Option<(Hosts, Deployment, bool)>>` in `crates/desktop/src/web/mod.rs` with `Mutex<Option<PendingPreflight>>` storing `{ hosts, deployment, sni, enroll_key, pair, created_at }` (e.g., 10-minute TTL). In `start_install`, if a matching `PendingPreflight` exists and is fresh, take its `Pair` and `Deployment` directly into `stack.install_with_prompt`; otherwise fall back transparently to `plan_with_prompt`.
  - Add a `SilentPrompt` (`crates/desktop/src/web/ops.rs`) implementing `ssh::Prompt` that immediately returns `Err(anyhow!(AuthCancelled))` without queueing a browser auth modal. Use `SilentPrompt` for automatic background sync on boot when `app_key_enrolled` is true, and use `WebPrompt` for explicit user-triggered `/api/sync`.
  - Add endpoints in `crates/desktop/src/web/api.rs`:
    - `GET /api/owner/qr` (inline QR SVGs + `vless://` link for Owner)
    - `GET /api/devices/:id/qr` extended with optional `xray: { link, qr_svg }`
    - `POST /api/devices/:id/reissue` (verify gateway peer -> revoke -> issue fresh -> return new device + QR)
    - `GET /api/devices/next-start?prefix=...` and `POST /api/devices/batch-zip`
    - `POST /api/sync` (accepting `{ silent?: bool }`, refreshing health, server `vpn-node` versions vs `env!("CARGO_PKG_VERSION")`, and gateway devices)
    - `GET /api/alerts` & `POST /api/alerts` (wrapping `Request::Alerts`)
    - `POST /api/servers/rollback` (confirmed `Stack::rollback_with_prompt`) and `POST /api/servers/update` (re-running image load + up via `Stack::install_with_prompt` against current `deployment.json`)
    - `GET /api/settings/dns` & `POST /api/settings/dns`
    - Extend `SetupRequestBody` in `start_preflight` / `start_install` with optional `sni` (defaulting to `app.config.sni`), validated via `vpn_domain::routing::destination` and domain checks matching `Deployment::validate`.

### 7. Frontend build & UI updates (`crates/desktop/web-app/` -> `crates/desktop/web/`)
- **Choice**: Update React pages (`DevicesPage.tsx`, `SettingsPage.tsx`, `SetupPage.tsx`), `AppContext.tsx`, `types.ts`, and `i18n.ts` (correcting `mode_original_title` / `mode_original_desc` copy in both RU/EN and adding group-switch confirmation, protocol tabs, Owner QR, reissue button, batch ZIP download, alerts/versions/update/rollback/DNS sections, and Setup SNI field), then rebuild `crates/desktop/web/` with `npm run build`.
- **Rationale**: Keeps `crates/desktop/web/` pre-built in git so CI and `cargo build` remain pure Rust with zero Node.js dependency.

## Risks / Trade-offs

- **Brief Xray connection drop on guest issue/revoke**: Restarting the `xray` container reloads `/etc/vpn-xray/config.json` in ~1s, dropping active TCP VLESS connections for ~1s while AmneziaWG (`va-users`) stays uninterrupted. → Acceptable for infrequent guest management; document in `design.md` and UI copy.
- **Cached SSH `Pair` becomes stale between Preflight and Install**: An operator might leave the Review screen open long enough for SSH to drop. → Guard `PendingPreflight` with a 10-minute TTL and fall back cleanly to `plan_with_prompt` if `install_with_prompt` encounters a disconnected SSH transport before making remote mutations.
- **Older `vpn-node` versions missing new fields/opcodes**: Desktop v2.3+ could connect to a v2.2.0 server before updating. → Use `#[serde(default)]` on `Device` fields, treat `None` `reality` on guest `Access` as "Xray not available on server yet", ignore missing `reload-xray` opcode on older sessions, and surface the "Update available" badge in Settings.
- **Silent startup sync on revoked/changed SSH key**: Background sync could trigger an unwanted password prompt modal. → Use `SilentPrompt` so any auth challenge aborts background sync silently while leaving offline devices usable.

## Migration Plan

1. Existing deployments continue running with zero forced downtime; on opening Settings or running Sync, the operator sees the server `vpn-node` versions vs. desktop version and can trigger a one-click server update when ready.
2. Existing guest peers in `devices.json` without `uuid` continue working on AmneziaWG seamlessly and receive a UUID if re-issued (or via future key rotation).
3. Backup archives (`.tvpn`) remain backward-compatible; newly added `Xray.txt` and `dns.json` files are included in new exports and sanitized on restore.
