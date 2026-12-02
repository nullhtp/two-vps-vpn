# web-device-dashboard Specification

## Purpose

Provide an everyday consumer-friendly dashboard for managing devices, sharing QR codes or instructions with live handshake confirmation, checking website routes, managing backups, and adjusting simplified settings.

## Requirements

### Requirement: Main dashboard shows saved devices offline and plain-language tunnel health
When a server pair is already configured or restored, the Web UI SHALL open directly on the Devices dashboard without requiring SSH, showing saved devices alongside a plain-language VPN status banner using browser-local timestamps.

#### Scenario: Returning user opens dashboard offline
- **WHEN** a user opens the Web UI with an existing configured deployment
- **THEN** the dashboard immediately lists locally saved devices and the Owner profile without initiating an SSH connection.

#### Scenario: Tunnel status banner uses plain language and local time
- **WHEN** the tunnel has been checked or has not been checked yet
- **THEN** the top banner displays a clear status ("VPN is working", "Not checked yet", or "Connection issue"), formats any timestamp in the user's local timezone/relative wording (never raw UTC), and provides a Check button and expandable technical details.

### Requirement: Inline QR code sharing with real-time handshake confirmation
Selecting or issuing a device SHALL display its details and multi-chunk AmneziaVPN QR code(s) directly inside the dashboard panel, with live handshake status updates for nearby phones.

#### Scenario: Multi-chunk QR displayed inline
- **WHEN** a user views a device with a locally available profile
- **THEN** the device panel renders the AmneziaVPN QR code(s) inline with clear step indicators (such as `1 of 2`, `2 of 2`) and plain-language scanning steps without opening a separate file outside the app.

#### Scenario: Live handshake confirmation while scanning
- **WHEN** a user issues a new device and opens its QR view
- **THEN** the Web UI streams gateway handshake checks in real time, updates the status badge as soon as the phone connects, and cancels polling cleanly if the user navigates away.

### Requirement: Recipient-friendly remote sharing and batch creation
The Web UI SHALL provide browser downloads for `.conf` files and self-contained illustrated HTML setup cards, one-click copyable messenger instructions, duplicate-name resolution, and batch device creation.

#### Scenario: Remote sharing options for a friend or second device
- **WHEN** a user chooses "Send to another device / friend" for a guest profile
- **THEN** they can download the `.conf` file, download a self-contained HTML instruction card (with AmneziaVPN download links for iOS, Android, macOS, and Windows), or copy a ready-to-send message to the clipboard.

#### Scenario: Duplicate device name handling
- **WHEN** a user submits a device name that already exists in the active group
- **THEN** the dialog offers "Open existing device" (preserving its key) or choosing a different name.

#### Scenario: Batch creation
- **WHEN** a user adds multiple devices by pasting a list of names or choosing a numbered prefix and count
- **THEN** the Web UI creates all profiles with progress feedback and offers downloading the resulting files and instructions.

### Requirement: Verified guest revocation and owner protection
The Web UI SHALL verify a guest device against live gateway data before prompting for named revocation confirmation, while protecting the Owner entry from revocation.

#### Scenario: Revoke verified guest
- **WHEN** a user clicks "Revoke access" on a guest and live gateway verification matches its identity
- **THEN** a confirmation dialog names the device and, upon explicit confirmation, revokes only that key and refreshes the device list.

#### Scenario: Owner profile selected
- **WHEN** a user selects the Owner device
- **THEN** the panel offers downloading owner profiles and hides guest revocation.

### Requirement: Visual website route checker, drag-and-drop backup/restore, and simplified settings
The Web UI SHALL include a visual website exit checker, browser-based encrypted backup download and drag-and-drop restore, and plain-language route-mode and language settings.

#### Scenario: Visual website route lookup
- **WHEN** a user enters a website domain in "Check website"
- **THEN** the UI shows a visual path indicating whether the site sees the Russia server IP, the abroad server IP, or mixed exits, placing raw IP addresses under expandable details.

#### Scenario: Browser backup and drag-and-drop restore
- **WHEN** a user creates an encrypted backup or restores one in the Backup view
- **THEN** export triggers a browser file download of the `.tvpn` archive after password confirmation, and restore accepts a dropped or picked `.tvpn` file and password (prompting to pick the active pair if an older archive contains multiple pairs).

#### Scenario: Simplified route-mode settings
- **WHEN** a user opens Settings to switch profile groups
- **THEN** the UI presents plain-language choices ("Smart mode: Russian sites direct, others abroad" and "All traffic via abroad server") instead of raw internal group names, alongside re-setup and diagnostics actions.
