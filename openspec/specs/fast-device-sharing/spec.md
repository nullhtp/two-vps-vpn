# fast-device-sharing Specification

## Purpose

Make everyday VPN access sharing faster and clearer by supporting one-click `vpn://` key copy, Owner QR codes, verified key reissuance, batch ZIP export, and per-device traffic statistics.

## Requirements

### Requirement: One-click vpn:// share link copying for guests
The guest device panel SHALL provide a one-click copy action for the AmneziaVPN `vpn://` share link alongside an option to include the `vpn://` key when copying messenger instructions.

#### Scenario: Copy raw vpn:// key from guest details
- **WHEN** a user opens a guest device with a locally available profile and activates "Copy vpn:// key"
- **THEN** the `vpn://...` string is copied to the clipboard and a confirmation toast is displayed.

#### Scenario: Copy messenger instructions with embedded key
- **WHEN** a user copies messenger instructions with the key option enabled
- **THEN** the copied message contains both the AmneziaVPN installation steps and the guest's `vpn://...` import link.

### Requirement: Owner inline QR codes and protocol guidance
The Owner device panel SHALL display inline QR codes for both the AmneziaVPN WireGuard profile and the Xray VLESS/REALITY link, a one-click copy button for the `vless://` link, and plain-language descriptions distinguishing each downloadable profile format.

#### Scenario: Owner views inline QR codes without extra downloads
- **WHEN** a user selects the Owner device with locally saved profiles
- **THEN** the panel displays inline QR codes for the primary AmneziaVPN WireGuard profile and the `vless://` fallback link, explains the difference between AmneziaVPN, native AWG31, and Xray TCP profiles, and preserves direct file downloads.

### Requirement: Verified key reissuance for gateway-only devices
When a guest device exists on the gateway without a locally saved profile, the Web UI SHALL provide a verified "Reissue key" action that revokes the inaccessible gateway key and issues a new local profile under the same device name.

#### Scenario: Reissue a device created on another computer
- **WHEN** a user selects a gateway-only guest (`gateway_known` true, `local_available` false), confirms reissuance after gateway identity verification, and SSH succeeds
- **THEN** the old gateway key is revoked, a fresh key with the same name is issued and saved locally, and the panel opens its QR code and live handshake monitor.

#### Scenario: Reissue aborted on identity mismatch
- **WHEN** the gateway device identity changed before confirmation or the server is unreachable
- **THEN** reissuance stops without revoking or overwriting any key and displays a remediation error.

### Requirement: Auto-numbered batch creation and single ZIP archive export
Batch creation in prefix mode SHALL automatically suggest the next unused sequence number for the active group, and batch completion SHALL allow downloading all newly issued profiles and HTML instruction cards in a single `.zip` archive.

#### Scenario: Prefix mode avoids existing sequence numbers
- **WHEN** `Guest-01` and `Guest-02` already exist in the active group and the user opens Batch Add in prefix mode with prefix `Guest`
- **THEN** the initial start number defaults to the next unused index (`3`).

#### Scenario: Download batch output as one ZIP file
- **WHEN** a batch issuance completes for multiple devices
- **THEN** the completion dialog provides a single "Download all (.zip)" button yielding an archive containing each device's `.conf` file, standalone HTML card, and Xray link file when available.

### Requirement: Per-device live traffic statistics
The node gateway SHALL report optional received and transmitted byte counters per active peer from AmneziaWG alongside the last handshake timestamp, and the Web UI SHALL display human-readable traffic totals when available.

#### Scenario: Gateway reports peer traffic counters
- **WHEN** the desktop refreshes devices or checks a device against an updated gateway node
- **THEN** each active device row includes `rx_bytes` and `tx_bytes` counters and the Web UI renders formatted transfer totals alongside the relative last-seen time.

#### Scenario: Older gateway node without traffic counters
- **WHEN** the desktop queries an older gateway node that omits traffic fields
- **THEN** device listing succeeds normally and the UI omits traffic counters without error.
