# guided-web-setup Specification

## Purpose

Guide non-technical users through buying requirements, configuring both servers, reviewing installation progress live in the browser, and connecting their first device.

## Requirements

### Requirement: Welcoming first-run screen and VPS preparation guide
On first launch with no configured deployment, the Web UI SHALL present a plain-language overview of how the two-server VPN works, a primary setup action, a restore backup action, a collapsible VPS preparation checklist, and an action to open the step-by-step VPS registration guide.

#### Scenario: First launch without saved servers
- **WHEN** a user opens the Web UI with no configured server pair
- **THEN** the home screen displays a visual 3-step traffic overview, "Set up my VPN", "Restore from backup", an action to open the step-by-step VPS registration guide, and an expandable checklist explaining the two-VPS requirements (Russia + abroad, Ubuntu or Debian 12/13, x86-64, public IPv4 + IPv6, TUN).

#### Scenario: Opening VPS registration guide from welcome screen
- **WHEN** the user activates the VPS registration guide action on the welcome screen
- **THEN** the step-by-step VPS registration guide modal opens over the welcome screen and returns the user to the welcome screen when closed.

### Requirement: Two-server setup wizard with progressive disclosure
The setup wizard SHALL show two clearly labeled server cards ("Server in Russia" and "Server abroad") exposing only address and password/auth fields by default, hiding login, SSH port, and SSH config path under an expandable Advanced section, providing access to the step-by-step VPS registration guide without clearing entered drafts, and preserving drafts on errors.

#### Scenario: Server cards hide advanced SSH fields by default
- **WHEN** the user opens the two-server setup wizard
- **THEN** each card prompts only for server IP/host and password (plus smart paste), while login (defaulting to `root`), SSH port (defaulting to `22`), and SSH config remain collapsed under Advanced settings.

#### Scenario: Preflight error on the second server
- **WHEN** server A passes checks and server B fails due to invalid input, wrong password, unreachable host, missing IPv6, disabled TUN, or unsupported CPU architecture
- **THEN** the wizard highlights server B with a plain-language explanation and remediation hint while retaining all entered values for both servers.

#### Scenario: Opening VPS registration guide during setup preserves form draft
- **WHEN** the user enters partial values in Server A, Server B, or advanced setup fields, opens the VPS registration guide, navigates steps, and closes the guide
- **THEN** all previously entered addresses, passwords, login, SSH port, SSH config path, SNI domain, and key-enrollment toggle values remain unchanged.

### Requirement: Live installation progress and explicit review
After preflight succeeds, the Web UI SHALL display a concise pre-install confirmation with expandable port details and stream live per-server installation progress and image upload progress to the browser.

#### Scenario: Review before committing installation
- **WHEN** address checks and server inspection succeed
- **THEN** the user sees both server roles, an optional toggle to inspect planned ports, and an explicit "Start installation" button before any containers are installed.

#### Scenario: Live progress streaming during installation
- **WHEN** installation runs after confirmation
- **THEN** the browser updates a human-readable stage stepper in real time (identifying server A or B and showing image upload progress percentage/bytes) without requiring page reloads.

### Requirement: Seamless handoff to first device
Upon installation completion, the Web UI SHALL separate container installation status from tunnel verification and offer an immediate path to connect the first device.

#### Scenario: Verified installation handoff
- **WHEN** installation finishes and the tunnel between servers A and B is verified
- **THEN** the completion screen shows a green confirmation and a prominent "Connect my first phone" button leading directly into device naming with a friendly suggested name.

#### Scenario: Unconfirmed tunnel handoff
- **WHEN** services install successfully but tunnel verification is inconclusive
- **THEN** the completion screen states that the servers are installed while the link is not yet confirmed, offering "Check again" and "Connect a device anyway".

### Requirement: Step-by-step VPS registration guide modal
The Web UI SHALL provide a bilingual (Russian and English) multi-step modal guide explaining how to register two compatible VPS servers (Server A in Russia and Server B abroad) using FirstByte as a concrete visual example while clarifying that any compatible KVM hoster works.

#### Scenario: Stepping through the two-server registration walkthrough
- **WHEN** the user opens the VPS registration guide modal
- **THEN** the user can navigate sequentially (Next/Back) or jump directly between 6 steps covering required parameters, account creation and Virtual Servers order, datacenter selection (Russia + abroad), plan selection, OS/IPv4/IPv6 configuration and payment, and finding credentials in the activation email to paste into the setup form, and can close the modal via the Close button, backdrop click, or Escape key.

#### Scenario: Bilingual localization of the guide
- **WHEN** the user switches the Web UI language between Russian and English
- **THEN** all guide titles, mandatory parameter descriptions, walkthrough instructions, screenshot alt texts, captions (including English notes explaining Russian panel labels shown in the example screenshots), and navigation controls update immediately in the selected language.

### Requirement: Complete mandatory VPS parameter specification
The registration guide SHALL prominently list every mandatory technical parameter required for preflight and installation on both Server A and Server B, separated from practical sizing and billing recommendations.

#### Scenario: Viewing mandatory parameters and recommendations
- **WHEN** the user views the requirements step of the VPS registration guide
- **THEN** the guide explicitly lists all mandatory requirements—two separate VPS servers (one in Russia and one abroad), KVM virtualization, Intel/AMD x86-64 CPU (not ARM), Ubuntu or Debian 12/13 for automatic Docker installation (or another Linux distribution with Docker Engine and Compose v2 preinstalled), at least 1 host-bound public IPv4 address, at least 1 public routed IPv6 address on both servers with IPv6 connectivity between them, enabled `/dev/net/tun` (TUN/TAP), and `root` or `sudo` SSH access—and separately lists recommendations (at least 1 vCPU, 1 GB RAM, 10 GB SSD, no control panel, sufficient traffic allowance such as `KVM-SSD-1-FIN` over `START`, and paying 1–3 months ahead).

### Requirement: Offline embedded and sanitized guide screenshots
All guide screenshots SHALL be redacted of personal data and credentials, compressed, embedded in the desktop binary, and served locally over the authenticated loopback server under strict offline Content-Security-Policy with click-to-zoom inspection.

#### Scenario: Authenticated offline loading and zoom inspection
- **WHEN** the user views a walkthrough step that includes a screenshot in an authenticated session
- **THEN** the browser loads the image from a same-origin `/guide/<filename>` endpoint backed by binary-embedded assets with zero external network requests and strict offline CSP headers, and activating the screenshot opens a zoomed view dismissible by click or Escape.

#### Scenario: Unauthenticated or invalid guide image requests rejected
- **WHEN** a request for `/guide/<filename>` arrives without a valid session cookie or with an invalid `Host` header
- **THEN** the server rejects the request with HTTP 403, and requests with a valid session for unknown or traversal filenames return HTTP 404.

#### Scenario: Bundled screenshots contain no personal data or credentials
- **WHEN** the five Stage-1 example screenshots are prepared and bundled
- **THEN** personal email addresses, account balances, existing server IDs/domains/IPs, login-IP notifications, recipient names, and the entire VMmanager credentials section are redacted or cropped out.
