# guest-xray-fallback Specification

## Purpose

Provide each guest device with an individually revocable Xray VLESS/REALITY (TCP) fallback profile alongside AmneziaWG (UDP), keeping access working on networks that restrict UDP.

## Requirements

### Requirement: Per-guest revocable Xray VLESS/REALITY credentials on node
The node gateway SHALL assign each active guest a unique UUID, include all active guest UUIDs and the Owner UUID in the Xray server configuration, and omit revoked or missing guests when issuing or revoking devices.

#### Scenario: Issue guest assigns individual Xray credential
- **WHEN** a new guest device is issued on a node supporting per-guest Xray
- **THEN** the node generates and persists a unique UUID for that guest, updates the Xray server configuration, and returns the guest's `reality` credentials in the issue response while keeping the Owner UUID distinct.

#### Scenario: Revoke guest removes its Xray access immediately
- **WHEN** a guest device is revoked on the node
- **THEN** the node removes that guest's UUID from the Xray server configuration and reloads Xray so the revoked `vless://` link can no longer authenticate, without interrupting other users or AmneziaWG tunnels.

### Requirement: Non-disruptive Xray reload on membership change
The remote SSH session script SHALL support reloading only the Xray service container after guest issue or revocation so active AmneziaWG tunnels remain uninterrupted.

#### Scenario: Reload Xray without restarting gateway
- **WHEN** the desktop issues or revokes a guest that includes Xray credentials
- **THEN** the desktop invokes the Xray reload operation on the gateway server, leaving the `gateway` container and `va-users`/`va-link` interfaces running.

### Requirement: Desktop persistence and backup of guest Xray profiles
The desktop application SHALL save each guest's `vless://` link locally alongside its WireGuard profile inside the pair directory, include it in encrypted `.tvpn` backups, delete it upon revocation, and remain compatible with older nodes.

#### Scenario: Local storage and cleanup on revoke
- **WHEN** a guest with Xray credentials is issued and later revoked
- **THEN** its `Xray.txt` link file is saved inside its guest folder (included automatically in `.tvpn` exports) and deleted alongside `VPN.conf` when the guest is revoked.

#### Scenario: Older node without guest Xray support
- **WHEN** the desktop issues a guest against an older node that returns no `reality` payload
- **THEN** WireGuard `.conf` issuance succeeds normally and Xray fallback UI is omitted for that guest.

### Requirement: Protocol switcher in Web UI and standalone recipient HTML card
The Web UI guest panel and the downloadable recipient HTML card SHALL let users switch between AmneziaWG (UDP, primary) and VLESS/REALITY (TCP, fallback) when Xray credentials exist.

#### Scenario: Switch protocol in Web UI guest panel
- **WHEN** a user opens a guest that has Xray fallback credentials and selects the Xray/TCP tab
- **THEN** the panel displays an inline QR code for the `vless://` URI, a one-click copy button, and a `.txt` download action, while keeping strict CSP compliance.

#### Scenario: Offline recipient HTML card includes TCP fallback
- **WHEN** a user downloads the standalone HTML instruction card for a guest with Xray fallback
- **THEN** the HTML card includes a collapsible TCP fallback section containing the `vless://` QR code and copyable URI with `default-src 'none'; style-src 'unsafe-inline'` CSP and zero scripts.
