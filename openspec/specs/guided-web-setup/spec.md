# guided-web-setup Specification

## Purpose

Guide non-technical users through buying requirements, configuring both servers, reviewing installation progress live in the browser, and connecting their first device.

## Requirements

### Requirement: Welcoming first-run screen and VPS preparation guide
On first launch with no configured deployment, the Web UI SHALL present a plain-language overview of how the two-server VPN works, a primary setup action, a restore backup action, and a collapsible VPS preparation checklist.

#### Scenario: First launch without saved servers
- **WHEN** a user opens the Web UI with no configured server pair
- **THEN** the home screen displays a visual 3-step traffic overview, "Set up my VPN", "Restore from backup", and an expandable checklist explaining the two-VPS requirements (Russia + abroad, Ubuntu, x86-64, public IPv4 + IPv6, TUN).

### Requirement: Two-server setup wizard with progressive disclosure
The setup wizard SHALL show two clearly labeled server cards ("Server in Russia" and "Server abroad") exposing only address and password/auth fields by default, hiding login, SSH port, and SSH config path under an expandable Advanced section, and preserving drafts on errors.

#### Scenario: Server cards hide advanced SSH fields by default
- **WHEN** the user opens the two-server setup wizard
- **THEN** each card prompts only for server IP/host and password (plus smart paste), while login (defaulting to `root`), SSH port (defaulting to `22`), and SSH config remain collapsed under Advanced settings.

#### Scenario: Preflight error on the second server
- **WHEN** server A passes checks and server B fails due to invalid input, wrong password, unreachable host, missing IPv6, disabled TUN, or unsupported CPU architecture
- **THEN** the wizard highlights server B with a plain-language explanation and remediation hint while retaining all entered values for both servers.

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
