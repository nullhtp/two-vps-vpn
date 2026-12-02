# broader-vps-compatibility Specification

## Purpose

Expand out-of-the-box VPS distribution compatibility and expose essential disguise-domain and DNS settings in the Web UI.

## Requirements

### Requirement: Automatic Docker installation on Debian as well as Ubuntu
The remote session script SHALL support automatic installation of Docker Engine and the Compose CLI plugin on Debian 12/13 and Ubuntu. Fresh Debian installations use Docker's signed APT repository. Ubuntu uses its distribution packages. Setup guidance and error hints SHALL reflect both distributions.

#### Scenario: Preflight and install on Debian 12 VPS
- **WHEN** `install-docker` runs on a fresh Debian 12/13 server without Docker installed
- **THEN** it installs Docker Engine (`docker-ce`) and the Compose plugin (`docker-compose-plugin`) non-interactively via Docker's signed APT repository, enables and starts `docker`, and returns Docker and Compose versions.

#### Scenario: Unsupported non-Debian/Ubuntu OS
- **WHEN** `install-docker` runs on another Linux distribution without Docker preinstalled
- **THEN** it fails with a clear hint advising Ubuntu or Debian or manual Docker Compose v2 installation.

### Requirement: Configurable REALITY disguise domain (SNI) in Setup UI
The Web UI setup form SHALL allow customizing the REALITY disguise domain (`sni`, defaulting to `www.wikipedia.org`) under Advanced settings, validating it as a domain name before preflight and installation.

#### Scenario: Setup with custom SNI domain
- **WHEN** a user enters a valid domain such as `www.example.org` in Setup Advanced settings and runs preflight and install
- **THEN** the generated deployment plan and Xray/NGINX configurations use that domain instead of the default.

#### Scenario: Invalid SNI rejected on form validation
- **WHEN** a user enters an IP address or malformed hostname as SNI
- **THEN** preflight validation returns a field error on the SNI input without starting SSH connections.

### Requirement: Per-deployment client DNS configuration
Users SHALL be able to select a client DNS preset (default Cloudflare/Google, AdGuard DNS, or custom IPv4 addresses) in Settings, stored per deployment pair without altering the server deployment manifest, and applied to newly generated or exported WireGuard profiles.

#### Scenario: Select AdGuard DNS preset and issue a device
- **WHEN** a user selects the AdGuard DNS preset in Settings and issues a new guest device
- **THEN** the generated `.conf` and `vpn://` payload use `94.140.14.14, 94.140.15.15` in the `[Interface] DNS` field while `deployment.json` parity with the servers remains intact.

#### Scenario: Reject invalid custom DNS input
- **WHEN** a user enters non-IPv4 text or an empty custom DNS list
- **THEN** Settings rejects the input with a validation error and preserves the previous DNS setting.
