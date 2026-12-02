# Proposal

## Why

Everyday use of `VPNAccess` still leaves several high-value gaps between what the two-VPS architecture supports and what non-technical users and operators actually need: guests are limited to AmneziaWG (UDP) even though Xray VLESS/REALITY (TCP) is already running on both servers, sharing lacks one-click `vpn://` links, owner QR codes, and batch ZIP downloads, existing backend operations (monitoring alerts, server versions, rollback, Debian auto-Docker, custom SNI) are hidden from the Web UI, and the `original` route-mode description misleads users about how Russian traffic is routed. Closing these gaps turns the existing Web UI and node stack into a complete, resilient, zero-terminal VPN product while keeping pure-Rust single-binary distribution intact.

## What Changes

- **Fast device sharing & visibility**: Add one-click `vpn://` link copying for guests, inline QR codes and `vless://` copying with clear protocol labels for the Owner card, one-click verified key reissuance for gateway-only devices, automatic next-number calculation and single `.zip` download for batch creation (pure Rust, zero new crates), and live per-device RX/TX traffic stats from `awg show va-users dump`.
- **Per-guest revocable Xray fallback**: Generate an individual UUID per guest in `vpn-node` (`devices.json` + regenerated `/etc/vpn-xray/config.json`) with a non-disruptive `reload-xray` hook in `session.sh`, store `Xray.txt` alongside `VPN.conf` in the desktop store/backups, and add an AmneziaWG (UDP) / VLESS+REALITY (TCP) switcher to the Web UI device panel and standalone recipient HTML card.
- **Web server operations & UX accuracy**: Fix `Group::Original` copy in the Web UI and docs to accurately explain encrypted relay through B (with Russian exits still routed via A) and warn before switching groups; expose webhook alerts, server vs. bundled `vpn-node` version visibility, one-click server update, and safe stack stop (`rollback`) in Settings; unify health/device/version sync (with optional silent background sync when an app key is enrolled); and reuse approved preflight connections during installation instead of re-probing from scratch.
- **Broader VPS compatibility & configuration**: Extend `install-docker` in `session.sh` to support Debian 12/13 alongside Ubuntu, expose configurable REALITY disguise domain (`sni`) under Setup advanced settings, and add per-pair client DNS selection (presets or custom IPv4) in Settings applied to newly issued/exported WireGuard configs without breaking `deployment.json` server parity.
- **Out of scope**: ARM64 server container image builds (`VPN-Node-linux-arm64`), per-domain dynamic routing exceptions in nftables, native system-tray/webview shells, and archiving the completed `add-guided-web-ui` change.

## Capabilities

### New Capabilities

- `fast-device-sharing`: One-click `vpn://` copy, Owner inline QR codes and protocol guidance, verified reissue of gateway-only devices, auto-numbered batch creation with pure-Rust `.zip` export, and per-device RX/TX traffic stats.
- `guest-xray-fallback`: Per-guest revocable VLESS/REALITY/XHTTP credentials on `vpn-node`, non-disruptive Xray reload on issue/revoke, local/backup `Xray.txt` persistence, and UDP/TCP fallback switching in the Web UI and recipient HTML card.
- `web-server-operations`: Accurate route-mode labeling and group-switch confirmation, webhook alert management, server version/update/rollback controls, unified silent-capable sync, and preflight state reuse during setup installation.
- `broader-vps-compatibility`: Automatic Docker setup on Debian as well as Ubuntu, customizable REALITY `sni` in the Setup UI, and per-deployment client DNS configuration.

### Modified Capabilities

## Impact

- **Node (`crates/node`)**: `peers.rs`, `identity.rs`, `main.rs` (per-guest `uuid` in `devices.json`, dynamic Xray `clients` list, `awg show va-users dump` traffic parsing).
- **Domain (`crates/domain`)**: `deployment.rs` (`Device` optional `rx_bytes`/`tx_bytes`), `profile.rs` (guest `Xray` support).
- **Platform (`crates/platform`)**: `resources/session.sh` (`debian` support in `install-docker`, `reload-xray` opcode), `sharing.rs` (VLESS QR rendering, pure-Rust `.zip` builder using `flate2::Crc`, optional TCP fallback section in recipient HTML card).
- **Application (`crates/application`)**: `access.rs`, `saved.rs`, `lib.rs` (guest `Xray.txt` lifecycle, `reload-xray` invocation, `reissue_guest_with_prompt`, `next_free_batch_start`, per-pair `dns.json` settings, alerts/rollback helpers).
- **Desktop & Web UI (`crates/desktop`)**: `src/web/api.rs`, `src/web/mod.rs`, `src/web/friendly.rs`, `web-app/src/` rebuilt into embedded `web/` assets (zero Node.js required in CI; zero new Cargo dependencies).
- **Documentation**: `README.md`, `README.en.md`, `docs/operations.ru.md`, `docs/operations.en.md`.
