# Tasks

## 1. Domain & Node Contracts

- [x] 1.1 Extend `Device` in `crates/domain/src/deployment.rs` with `#[serde(default, skip_serializing_if = "Option::is_none")]` `rx_bytes` and `tx_bytes` fields, and verify deserialization with and without those fields via `cargo test --locked -p vpn-domain`.
- [x] 1.2 Add per-guest `#[serde(default)] uuid: Option<String>` to `Peer` in `crates/node/src/peers.rs`, generate guest UUIDs on `peers::issue`, populate `Access.reality` for guests, and pass all active UUIDs (owner + guests) into `Identity::xray_config` in `crates/node/src/identity.rs` during `initialize`, `recover`, `issue`, and `revoke`; verify with `cargo test --locked -p vpn-node`.
- [x] 1.3 Update `peers::devices` in `crates/node/src/peers.rs` to parse `awg show va-users dump` for handshake timestamps plus `rx_bytes` and `tx_bytes` counters; verify dump parsing edge cases with unit tests in `crates/node/src/tests.rs` via `cargo test --locked -p vpn-node`.

## 2. Platform Transport, Packaging & Backup

- [x] 2.1 Update `crates/platform/resources/session.sh` so `install-docker` accepts both `ubuntu` and `debian`, and add the `reload-xray` opcode (`owned && compose restart xray`); verify script syntax with `sh -n crates/platform/resources/session.sh`.
- [x] 2.2 Extend `crates/platform/src/sharing.rs` with `vless_qr_svg`, a pure-Rust `STORE` ZIP builder using `flate2::Crc` (zero new dependencies), and an optional TCP VLESS/REALITY fallback section inside `recipient_card_html` keeping strict CSP (`default-src 'none'; style-src 'unsafe-inline'`); verify with unit tests via `cargo test --locked -p vpn-platform`.
- [x] 2.3 Update `crates/platform/src/backup.rs` (`allowed` and `sanitized`) to permit and validate `containers/<pair>/dns.json` and `containers/<pair>/<group>/guests/<id>/Xray.txt`; verify backup round-trip tests pass via `cargo test --locked -p vpn-platform`.

## 3. Application Workflows

- [x] 3.1 Update `crates/application/src/access.rs` and `crates/application/src/saved.rs` to save and clean up `guests/<key_id>/Xray.txt`, expose `guest_xray_link` and `owner_xray_link`, invoke `reload-xray` (tolerating older nodes), implement `reissue_guest_with_prompt`, and add `next_free_batch_start`; verify with unit tests via `cargo test --locked -p vpn-application`.
- [x] 3.2 Add per-pair `dns.json` persistence and IPv4 validation in `crates/application` (`dns_setting` / `set_dns_setting`), wire it into `write_profile` without modifying `deployment.json`, and add `alerts_with_prompt` / `update_servers_with_prompt` helpers in `crates/application/src/lib.rs`; verify with `cargo test --locked -p vpn-application`.

## 4. Desktop Web Backend

- [x] 4.1 Update `crates/desktop/src/web/mod.rs` and `crates/desktop/src/web/ops.rs` to replace `pending_plan` with `PendingPreflight` (caching `Hosts`, `Deployment`, `sni`, `enroll_key`, `Pair`, and timestamp) and add `SilentPrompt` for zero-modal background sync; verify compilation and unit tests with `cargo test --locked -p vpn-desktop --lib`.
- [x] 4.2 Extend `crates/desktop/src/web/api.rs` and `crates/desktop/src/web/friendly.rs` with `/api/owner/qr`, Xray payload on `/api/devices/:id/qr`, `/api/devices/:id/reissue`, `/api/devices/next-start`, `/api/devices/batch-zip`, `/api/sync`, `/api/alerts`, `/api/servers/rollback`, `/api/servers/update`, `/api/settings/dns`, `sni` support/validation in setup preflight/install, `PendingPreflight` reuse in `start_install`, `rx_bytes`/`tx_bytes` in `DeviceDto`, and Debian error hints; verify via integration tests in `crates/desktop/tests/web.rs` (`cargo test --locked -p vpn-desktop --test web`).

## 5. Desktop Web Frontend & Embedded Bundle

- [x] 5.1 Update `crates/desktop/web-app/src/lib/types.ts`, `crates/desktop/web-app/src/lib/i18n.ts`, and `crates/desktop/web-app/src/context/AppContext.tsx` to fix `Group::Original` descriptions in RU/EN, add new API types/translations, expose unified/silent sync, and store server versions and DNS state; verify with `cd crates/desktop/web-app && npm run typecheck`.
- [x] 5.2 Update `DevicesPage.tsx` (one-click `vpn://` copy, messenger key toggle, AmneziaWG/VLESS protocol tabs, Owner inline QRs and protocol notes, gateway-only reissue flow, batch auto-start & `.zip` download, traffic stats formatting), `SettingsPage.tsx` (group-switch confirmation, DNS selector, alerts webhook form, server versions/update/rollback), and `SetupPage.tsx` (Debian checklist + custom SNI under Advanced); rebuild `crates/desktop/web/` with `cd crates/desktop/web-app && npm run build` and verify embedded asset tests in `cargo test --locked -p vpn-desktop`.

## 6. Documentation & Final Verification

- [x] 6.1 Update `README.md`, `README.en.md`, `docs/operations.ru.md`, and `docs/operations.en.md` to document Debian support, accurate `original` routing behavior, guest VLESS/REALITY fallback, `vpn://` copy, batch ZIP export, and Web UI alerts/updates/DNS settings; verify links and commands match implemented behavior.
- [x] 6.2 Run full workspace test suite (`cargo test --locked --workspace`) and `cd crates/desktop/web-app && npm run typecheck` to confirm all unit and integration tests pass with zero regressions.
