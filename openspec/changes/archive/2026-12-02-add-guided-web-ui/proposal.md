# Proposal

## Why

Even after the terminal navigation redesign, `VPNAccess` remains intimidating and error-prone for non-technical users: launching opens a black keyboard-only terminal window (`ratatui`), SSH and `sudo` prompts drop back to a raw TTY with invisible password input and cryptic OpenSSH host-key questions, QR sharing jumps between the terminal and a separate static `Scan.html`, timestamps display in UTC, and IT jargon (`Direct entry` / `Original entry`, `SSH alias`, `Gateway`, `Tunnel A ↔ B`) leaks into primary flows.

Adding a local, embedded, consumer-grade Web UI served directly by the existing `VPNAccess` binary removes the terminal barrier and technical jargon while preserving pure-Rust single-binary distribution across all 6 CI targets (Linux, macOS, and Windows on x64 and arm64, with zero Node.js in CI) and keeping all existing CLI subcommands, piped line menus, and `VPNAccess access` TUI flows fully compatible.

## What Changes

- Embed a zero-build, offline-capable, bilingual (Russian/English) Web UI (modern HTML, CSS, and ES modules embedded directly in the binary) served on `127.0.0.1:0` with session-token, cookie, and Origin/Host CSRF protection, opening automatically in the user's default browser on interactive launch with no subcommand (and explicitly via `VPNAccess web`).
- Preserve full backward compatibility: piped non-TTY stdin keeps the line menu, explicit `VPNAccess access` or `--tui` launches the `ratatui` TUI, and all existing CLI subcommands remain unchanged.
- Replace TTY-only credential handling in `crates/platform/src/ssh.rs` with a pluggable prompt/authentication layer (`Prompt` callback + OpenSSH `SSH_ASKPASS` self-callback helper) so SSH passwords, first-time host fingerprint confirmations, key passphrases, and `sudo` prompts happen inside the browser UI without falling back to an invisible terminal prompt.
- Add optional one-time enrollment of an app-managed Ed25519 SSH key during setup so subsequent everyday actions require zero server password prompts.
- Introduce a guided, plain-language setup wizard in the browser: pre-purchase VPS checklist, two-card Russia/Abroad server entry with smart hosting-email paste (extracting IP, login, port, and password), hidden advanced SSH settings, human-readable per-server validation, live Server-Sent Events (SSE) installation progress mapped from `InstallEvent`, and smooth handoff to connecting the first phone.
- Provide a consumer-friendly Devices dashboard: plain-language VPN health badge with browser-local relative timestamps, inline multi-chunk QR codes with real-time SSE handshake confirmation, recipient-friendly sharing (`.conf` download, standalone illustrated HTML instruction card, copy-ready messenger text with AmneziaVPN store links), batch device creation, verified guest revocation modal, visual website route checker, browser download/drag-and-drop encrypted backup & restore, and simplified route-mode settings.

## Capabilities

### New Capabilities

- `local-web-app`: Local loopback HTTP server lifecycle, session security, browser launch, compatibility routing (`web` default vs `access`/TUI/piped menu), and embedded bilingual light/dark UI foundation.
- `browser-ssh-auth`: Terminal-free SSH authentication mediation (passwords, host keys, key passphrases, `sudo` prompts in the browser), smart hosting-email credential parsing, and optional app-managed SSH key enrollment.
- `guided-web-setup`: Step-by-step non-technical setup wizard, preflight error recovery, live SSE installation stepper, and first-device handoff.
- `web-device-dashboard`: Everyday device management, inline QR + live handshake feedback, recipient-friendly sharing, visual site route lookup, encrypted backup/restore, and simplified settings.

### Modified Capabilities

## Impact

- Targets `crates/platform` (`ssh.rs`, prompt/askpass & key-enrollment helpers, enriched recipient HTML card in `sharing.rs`, `install-key` op in `resources/session.sh`), `crates/domain` (hosting snippet parser), `crates/application` (prompt-aware `Stack` connection hooks and structured QR/route/handshake helpers without breaking existing methods), and `crates/desktop` (new `web` module with local HTTP/SSE server + embedded frontend assets in `crates/desktop/web/`, plus CLI routing in `main.rs`).
- Keeps `terminal-navigation`, `device-access-management`, and `interactive-server-setup` intact for TUI and shared guarantees.
- Requires zero Node.js or npm in CI (`.github/workflows/rust-containers.yml`) and keeps the archive layout in `packaging/build.py` unchanged (all 6 native bundles remain single-binary + server image).
