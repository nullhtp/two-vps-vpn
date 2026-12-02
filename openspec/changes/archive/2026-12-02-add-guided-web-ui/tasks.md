# Tasks

## 1. Core SSH Prompt Mediation and Domain Helpers

- [x] 1.1 Add `parse_hosting_snippet` in `crates/domain/src/hosts.rs` to extract optional host/IP, login, SSH port, and password from unstructured hosting-provider email text, and verify with unit tests covering Russian/English labels, `IP:port`, `user@host`, IPv6, and malformed snippets (`cargo test -p vpn-domain`).
- [x] 1.2 Introduce a `Prompt` abstraction (`AuthKind`, `AuthDecision`, `TerminalPrompt`) in `crates/platform/src/ssh.rs` replacing direct `rpassword` calls for `sudo` prompts while preserving `Ssh::connect` compatibility, and verify existing tests compile and pass (`cargo test -p vpn-platform`).
- [x] 1.3 Implement detached OpenSSH `SSH_ASKPASS` self-callback support (`TVPN_ASKPASS_ADDR` / `TVPN_ASKPASS_SECRET` loopback protocol, prompt classification for password/passphrase/host-key, Unix `setsid` and Windows `CREATE_NO_WINDOW` detachment, and clean cancellation), and verify with a mock `ssh` script test covering password, host-key trust, `sudo`, and user cancellation (`cargo test -p vpn-platform`).
- [x] 1.4 Add app-managed Ed25519 SSH key generation (`<state_dir>/ssh/id_ed25519`, `0700`/`0600` permissions) in `crates/platform` and the idempotent `install-key` opcode in `crates/platform/resources/session.sh`, passing `-i <key>` when present while falling back on rejection, and verify key generation, permissions, and `session.sh` syntax/behavior via unit tests (`cargo test -p vpn-platform`).

## 2. Application and Sharing Helpers for Web UI

- [x] 2.1 Add prompt-aware `Stack` entry points (`connect_with_prompt`, `plan_with_prompt`, `install_with_prompt`, `inspect_servers_with_prompt`, `device_session_with_prompt`, `save_with_prompt`, `revoke_with_prompt`, `query_with_prompt`) in `crates/application`, keeping existing methods as `TerminalPrompt` wrappers, and verify `cargo test -p vpn-application`.
- [x] 2.2 Extend `crates/platform/src/sharing.rs` with structured inline QR SVG chunk output (`QrBundle`: share link + ordered SVG chunks + instructions) and a self-contained illustrated `recipient_card_html` generator (with iOS/Android/macOS/Windows AmneziaVPN links), and verify with unit tests asserting offline CSP/no external scripts and multi-chunk SVG output (`cargo test -p vpn-platform`).
- [x] 2.3 Add plain-language error mapping and structured DTOs in `crates/desktop/src/web/friendly.rs` (mapping SSH auth failures, unreachable host, missing IPv6, disabled `/dev/net/tun`, and non-x86-64 CPU errors into RU/EN user guidance plus expandable technical details), and verify with unit tests (`cargo test -p vpn-desktop --lib`).

## 3. Local HTTP/SSE Server and Compatibility Routing

- [x] 3.1 Build the zero-dependency loopback (`127.0.0.1:0`) HTTP/1.1 + SSE server (`std::net::TcpListener` in `crates/desktop/src/web/http.rs`) with launch token exchange (`/auth?token=...`), `HttpOnly; SameSite=Strict` session cookie, `X-VPN-Token` CSRF validation, `Host`/`Origin` checks, strict CSP headers, and idle-heartbeat/shutdown lifecycle, verified by HTTP security integration tests (`cargo test -p vpn-desktop`).
- [x] 3.2 Update `crates/desktop/src/main.rs` entry-point routing (`action: Option<Action>`, `Action::Web`, `--tui`, `--no-open`, `--port`, askpass child dispatch before CLI parsing) so interactive no-arg launches open the Web UI, piped stdin keeps the line menu, and `access`/`--tui` keep the `ratatui` TUI, verified by running `cargo test -p vpn-desktop --test menu`.
- [x] 3.3 Implement JSON REST and SSE endpoints in `crates/desktop/src/web/` for app state, language switch, hosting snippet parsing, preflight/install SSE streaming (`InstallEvent` + `auth_prompt` + cancel), offline devices list, inline QR + live handshake SSE polling, `.conf`/HTML/owner/batch exports, verified revocation, tunnel health check, website route lookup, and `.tvpn` backup export/restore upload, verified by end-to-end API tests against a temporary `Store` (`cargo test -p vpn-desktop`).

## 4. Embedded Bilingual Consumer Web UI (`crates/desktop/web/`)

- [x] 4.1 Create the embedded frontend shell (`index.html`, `styles.css`, `app.js`, `i18n.js`) with design tokens, responsive layout, automatic light/dark theme support, top navigation, instant RU/EN switcher, and session-closed view, verifying zero external network URLs and strict CSP compliance in browser/headless checks.
- [x] 4.2 Build the first-run welcome view and guided two-server setup wizard (3-step traffic overview, collapsible VPS buying checklist, Russia/Abroad server cards with smart-paste autofill and collapsed Advanced SSH fields, per-server error highlighting, pre-install summary + port toggle, live SSE installation stepper with upload progress bar, and first-device handoff).
- [x] 4.3 Build the interactive browser SSH authentication modal (handling SSH password, passphrase, `sudo`, and first-time host-key trust with show/hide toggle and technical fingerprint disclosure) connected to `/api/auth/<prompt_id>` and operation cancellation.
- [x] 4.4 Build the Devices dashboard and secondary views: plain-language VPN health banner with local relative timestamps, offline device list with Owner badge, inline multi-chunk QR viewer with live SSE handshake badge, recipient-friendly sharing modal (`.conf` download, HTML card download, one-click messenger text copy), batch creation, verified guest revocation modal, visual website route checker, browser backup download + drag-and-drop restore, and simplified route-mode settings.

## 5. End-to-End Verification and Documentation

- [x] 5.1 Run full Rust and bundle verification across workspace (`cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace --exclude vpn-node`, and `python3 -B -m unittest discover -s tests -p 'test_*.py'`) and confirm zero regressions in `menu.rs`, `terminal.py`, and `online.py`.
- [x] 5.2 Update `README.md` and `README.en.md` to document launching the default Web UI, `--tui` / `access` terminal fallback, and the guided setup/sharing flow, verifying all documented flags match `VPNAccess --help`.
