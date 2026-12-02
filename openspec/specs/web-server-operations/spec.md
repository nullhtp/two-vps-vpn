# web-server-operations Specification

## Purpose

Surface existing server lifecycle, monitoring, and accuracy controls in the Web UI while removing redundant setup SSH handshakes and clarifying routing modes.

## Requirements

### Requirement: Accurate route-mode descriptions and safe group switching
The Web UI SHALL describe `direct` and `original` routing modes accurately in plain language (clarifying that Russian sites still exit via A in `original` mode while B performs outer decryption) and confirm before switching modes when the target group has its own separate device list.

#### Scenario: Clear explanation of route modes in Settings
- **WHEN** a user views routing modes in Settings
- **THEN** `direct` is described as direct termination on A (default) and `original` is described as encrypted relay via A to B (A cannot inspect traffic; Russian sites still exit via A).

#### Scenario: Confirm switching to a group with separate devices
- **WHEN** a user selects a different routing mode in Settings
- **THEN** the UI explains that each mode maintains a separate device list (showing saved counts for both modes) and applies the switch upon confirmation.

### Requirement: Webhook monitoring alerts in Settings
The Web UI Settings page SHALL expose the node monitoring alert configuration, showing each server's alert status, failure count, and incident state, and allowing users to enable, disable, or update an HTTPS webhook URL.

#### Scenario: Configure and save HTTPS alert webhook
- **WHEN** an operator enters an `https://` webhook URL in Settings and enables alerts
- **THEN** the backend calls the node alerts RPC on both servers and displays the updated enabled/incident status per server.

#### Scenario: Reject non-HTTPS webhook URL
- **WHEN** an operator submits a non-HTTPS URL for alerts
- **THEN** validation rejects it with a clear message before modifying server state.

### Requirement: Server version visibility, one-click update, and safe rollback
Settings SHALL display the deployed `vpn-node` versions on servers A and B alongside the bundled desktop image version, allow triggering a server update when out of date, and offer a confirmed safe stack stop (rollback) that preserves volumes.

#### Scenario: Detect outdated server image and trigger update
- **WHEN** a health/sync check reports a server `vpn-node` version older than the desktop app's bundled version
- **THEN** Settings highlights the version difference and offers an "Update servers" flow that loads the new image and restarts services while preserving keys.

#### Scenario: Safe stop from Settings
- **WHEN** the user triggers "Stop VPN servers" in Settings and confirms the warning
- **THEN** the backend runs the existing rollback operation on both servers, keeping volumes and device keys intact for later re-install or resume.

### Requirement: Unified sync and silent key-enrolled startup refresh
The Devices dashboard SHALL offer a unified sync action that refreshes tunnel health, server versions, and the gateway device list together, and SHALL optionally run a silent background sync on startup only when an app-managed SSH key is enrolled.

#### Scenario: Unified manual sync
- **WHEN** the user activates Sync on the Devices dashboard
- **THEN** the backend updates tunnel health, server versions, and gateway device list in one flow with live SSE progress and browser auth prompt support if needed.

#### Scenario: Silent startup sync never interrupts with password prompts
- **WHEN** the Web UI loads with `app_key_enrolled` true and background sync runs
- **THEN** the dashboard renders local devices immediately, updates health/devices silently if key auth succeeds, and aborts silently without opening an SSH password prompt modal if interactive auth is required.

### Requirement: Reuse approved preflight state during setup installation
Running installation immediately after preflight in the Web UI SHALL reuse the validated deployment plan and already-authenticated SSH connections when inputs have not changed.

#### Scenario: Install directly after review without re-connecting from scratch
- **WHEN** a user finishes preflight review and clicks "Start installation" with unchanged server inputs
- **THEN** the backend reuses the cached preflight plan and live SSH pair (unless expired or disconnected, in which case it transparently reconnects).
