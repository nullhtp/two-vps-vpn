# Design

## Context

`two-vps-vpn` is a pure-Rust workspace (Rust 1.94.1) producing a single native binary (`VPNAccess` / `VPNAccess.exe`) paired with a server container image (`VPN-Node-linux-x64.tar.gz`) across 6 CI targets (Linux, macOS, and Windows on x64 and arm64 in `.github/workflows/rust-containers.yml`). Existing workflow layers are cleanly separated: `crates/domain` holds pure domain types and validation, `crates/platform` handles atomic state storage, encrypted backups, QR/file sharing, and OpenSSH transport (`ssh.rs`), `crates/application` coordinates synchronous `Stack` workflows (`plan`, `install`, `inspect_servers`, `devices`, `save_with_session`, `revoke`, `query`), and `crates/desktop` provides CLI actions and the `ratatui` TUI.

See `proposal.md` for motivation. Key constraints shaping this design:
- CI has no Node.js/npm toolchain and builds 6 native targets in `rust-containers.yml`; `packaging/build.py` and `tests/test_bundles.py` assert exact single-binary + server-image archive contents.
- Existing CLI commands, piped line-menu behavior (`crates/desktop/tests/menu.rs`), and `VPNAccess access` TUI flows (`crates/desktop/tests/terminal.py`, `online.py`, `tests/containers/lab.py`) must remain intact.
- `crates/platform/src/ssh.rs` currently spawns system `ssh` attached to the controlling terminal and calls `rpassword::prompt_password` directly for `sudo` prompts, which breaks when no interactive terminal is shown to the user.

## Goals / Non-Goals

**Goals:**
- Deliver a modern, offline-capable, bilingual (RU/EN) Web UI directly from `VPNAccess` without adding Node.js or OS WebView toolchain dependencies.
- Keep all credentials and secrets strictly in memory (`Zeroizing`) or local `0700`/`0600` store directories, isolated against cross-site and DNS-rebinding attacks on localhost.
- Mediate all SSH password, key passphrase, host-key trust, and `sudo` prompts inside the browser UI without ever falling back to invisible terminal input.
- Stream real-time progress (`InstallEvent`, auth prompts, device handshake polling) over Server-Sent Events (SSE) while keeping `crates/application`'s synchronous `Stack` architecture clean.
- Support optional app-managed Ed25519 SSH key enrollment during setup to eliminate repeated password prompts on subsequent sessions.

**Non-Goals:**
- Wrapping the app in Tauri/Electron or changing `.github/workflows/rust-containers.yml` / `packaging/build.py` bundle structure (can be layered on later using the same frontend assets if ever needed).
- Rewriting OpenSSH transport in pure Rust (`russh`)—OpenSSH remains the transport so existing `~/.ssh/config` aliases, ProxyJump, SSH agent, and OS keychains continue working.
- Removing or breaking the `ratatui` TUI (`VPNAccess access` / `--tui`), piped line menu, or CLI subcommands.

## Decisions

### Decision 1: Zero-build embedded Web frontend (`crates/desktop/web/`)

- **Choice**: Author the Web UI using semantic HTML5, modern CSS3 (custom properties, grid/flexbox, automatic light + `prefers-color-scheme: dark` theming), and modular ES2022 JavaScript stored in `crates/desktop/web/` and compiled into the binary with `include_str!` / `include_bytes!`.
- **Rationale**: Requires zero Node.js/npm build steps across all 6 CI runners, adds negligible binary size (<150 KB uncompressed), works 100% offline with strict `default-src 'self'` CSP, and keeps asset serving deterministic in `VPNAccess`.
- **Alternatives considered**:
  - *Tauri v2*: Better native window chrome, but adds WebView2/WebKitGTK system dependencies, installer packaging complexity across 6 architectures, and CI bundle changes.
  - *React/Vite SPA*: Adds Node.js build dependency to CI and complicates contributor setup for a UI with ~6 focused views.

### Decision 2: Synchronous local HTTP + SSE server (`std::net::TcpListener`)

- **Choice**: Implement a minimal, zero-dependency synchronous HTTP/1.1 + SSE server directly on `std::net::TcpListener` in `crates/desktop/src/web/http.rs`, avoiding `tokio`/`axum` or adding new external crates to `Cargo.lock`. Bind exclusively to `127.0.0.1:0` (ephemeral port).
- **Rationale**: `Stack` operations (`Ssh::connect`, `plan_with`, `install_with`, `inspect_servers`, `save_with_session`, `DeviceSession`) are synchronous blocking calls. Pairing `std::net::TcpListener` with `std::thread` workers and `std::sync::mpsc` channels requires zero new dependencies, works completely offline under `--locked` CI builds on all 6 targets, and gives full control over SSE stream flushing and socket lifecycle.
- **Security model**:
  - Launch generates a 256-bit random `launch_token` passed in the initial browser URL (`http://127.0.0.1:<port>/auth?token=<launch_token>`).
  - `GET /auth?token=...` validates the token in constant time, issues a random 256-bit `session_id` in an `HttpOnly; SameSite=Strict; Path=/` cookie plus a `csrf_token` returned to the client via `GET /api/state`, and redirects to `/`.
  - Every `/api/*` request checks: (a) `Host` header equals `127.0.0.1:<port>` (preventing DNS rebinding), (b) `Origin` header (when present on browser requests) equals `http://127.0.0.1:<port>`, (c) valid session cookie, and (d) for mutating `POST`/`DELETE` requests, `X-VPN-Token` header matching `csrf_token`.
  - Every HTML/asset response includes `Content-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'` and `Cache-Control: no-store`.
- **Operation streaming & cancellation**:
  - Long-running actions (`preflight`, `install`, `check`, `route`, `handshake`) create an operation record with a unique `op_id` and `mpsc` event queue.
  - The browser subscribes to `GET /api/events/<op_id>` (`Content-Type: text/event-stream`), receiving `progress`, `auth_prompt`, `done`, and `error` events.
  - `POST /api/events/<op_id>/cancel` signals cancellation (calling `DeviceSession::interrupt()` or terminating active SSH child processes).
- **Lifecycle**:
  - The UI maintains a lightweight heartbeat (`GET /api/heartbeat` SSE or periodic `POST /api/heartbeat`). When zero clients have an active connection for 30 seconds and no installation/operation is running (unless `--no-open` is passed), or upon `POST /api/shutdown`, the server performs an orderly shutdown.

### Decision 3: Terminal-free SSH authentication & app-managed SSH key (`browser-ssh-auth`)

- **Choice**: Introduce a `Prompt` trait in `crates/platform/src/ssh.rs` alongside a self-executing `SSH_ASKPASS` callback mode in `VPNAccess`.
  - `TerminalPrompt` preserves existing `rpassword` CLI/TUI behavior.
  - `WebPrompt` connects an active Web operation to an in-memory pending-prompt map keyed by `prompt_id`.
- **How OpenSSH prompts reach the browser**:
  - When `WebPrompt` is active, `ssh` spawns detached from any controlling TTY (`setsid` via `pre_exec` on Unix; `CREATE_NO_WINDOW` via `creation_flags` on Windows) with environment variables:
    - `SSH_ASKPASS=<current_exe_path>`
    - `SSH_ASKPASS_REQUIRE=force` (and `DISPLAY=vpn-access` for older OpenSSH compatibility)
    - `TVPN_ASKPASS_ADDR=127.0.0.1:<callback_port>` and `TVPN_ASKPASS_SECRET=<one_time_secret>`
  - When OpenSSH needs a password, passphrase, or host-key confirmation (`Are you sure you want to continue connecting (yes/no/[fingerprint])?`), it invokes `VPNAccess` with an internal flag/env detection (`TVPN_ASKPASS_ADDR` present). The child reads the prompt text from `argv[1]` (or stdin), posts it to the parent process's loopback callback listener, blocks until the user responds in the browser via `POST /api/auth/<prompt_id>`, writes the response to stdout, and exits cleanly.
  - `WebPrompt` classifies raw OpenSSH prompt strings and `sudo` prompts into structured JSON events (`kind`: `host_key` | `password` | `passphrase` | `sudo`, `role`: `A` | `B`, `host`, `fingerprint`, `raw_prompt`). Secrets are wrapped in `zeroize::Zeroizing`, never written to disk or logs.
  - Because `HostKeyChecking` defaults to OpenSSH's `ask`, unknown servers trigger a human-friendly "Trust this server for the first time?" browser dialog rather than silently bypassing MITM protection (`StrictHostKeyChecking=no` is avoided).
- **Optional app-managed SSH key enrollment**:
  - During setup, an opt-out (enabled by default) "Remember server access with a secure app key" toggle controls key enrollment.
  - When enabled, `crates/platform` generates an Ed25519 keypair (`ssh-keygen -t ed25519 -N "" -f <state_dir>/ssh/id_ed25519` or pure-Rust Ed25519 OpenSSH key writer) inside `<state_dir>/ssh/` with `0700`/`0600` permissions.
  - Note on `backup.rs` compatibility: `crates/platform/src/backup.rs` explicitly whitelists backup paths (`allowed()`). Keeping `<state_dir>/ssh/` outside the backup whitelist keeps local SSH keys device-bound and avoids altering the encrypted `.tvpn` manifest contract; if a backup is restored on a new machine, `Ssh::connect` naturally falls back to user keys or browser password prompt.
  - `crates/platform/resources/session.sh` gains an idempotent `install-key` opcode that safely appends the public key to `~/.ssh/authorized_keys` (creating `.ssh` with `0700` and `authorized_keys` with `0600` if needed, avoiding duplicates). When `<state_dir>/ssh/id_ed25519` exists, `ssh` passes `-i <key>` and `-o IdentitiesOnly=no` so existing `~/.ssh` keys and agents also still work.
- **Alternatives considered**:
  - *Switch to `russh`*: Eliminates OpenSSH dependency, but loses `~/.ssh/config` alias parsing, `ProxyJump` config rules, and SSH agent/PKCS#11 compatibility that existing users and tests (`terminal.py`, `online.py`, `lab.py`) rely on.

### Decision 4: Entry-point compatibility routing (`crates/desktop/src/main.rs`)

- **Choice**: Change `Args.action` from defaulted `Access` to `Option<Action>`, adding `Action::Web` and flags `--tui`, `--no-open`, and `--port <u16>`.
  - `None` + `--tui` -> existing TUI (`tui::run`).
  - `None` + `!stdin.is_terminal()` -> existing line menu (`tui::run`, keeping `crates/desktop/tests/menu.rs` green).
  - `None` + interactive terminal -> `Action::Web` (default consumer UX).
  - `Some(Action::Access)` -> existing TUI / line menu (keeping `terminal.py`, `online.py`, and `tests/containers/lab.py` green).
  - `Some(Action::Web)` -> Web UI server.
  - `--self-test` / `--app-version` and all non-interactive CLI subcommands behave identically.
- **Launchers (`vpn`, `VPN Access.cmd`, `Open VPN Access.command`)**: Continue invoking `VPNAccess` with `"$@"`. When `VPNAccess` starts in Web mode from a terminal launcher (like `Open VPN Access.command` on macOS), it prints a short bilingual status line with the local URL and explains that the browser is opening and the window can be minimized until exit.

### Decision 5: Structured application/sharing outputs & smart hosting-email parser

- **Choice**:
  - Extract a pure-Rust `parse_hosting_snippet(text: &str) -> ParsedEndpoint` helper in `crates/domain::hosts` (matching IPv4 addresses, `IP:port`, `user@host`, labeled lines like `IP / Host / Address`, `User / Login / Логин`, `Port / Порт`, `Password / Пароль`) with thorough unit tests; never stores extracted passwords outside frontend form state.
  - Extend `crates/platform/src/sharing.rs` with:
    1. A structured QR-chunk helper returning the `Access.vpn` share link plus raw SVG strings per chunk so the Web UI embeds crisp inline SVGs directly without spawning a separate `Scan.html` window.
    2. A self-contained recipient HTML instruction generator (`recipient_card_html`) with inline CSS, step-by-step instructions, direct AmneziaVPN download links (iOS App Store, Google Play, macOS, Windows), and the configuration/share link notice.
  - Add prompt-aware variants (`Stack::connect_with_prompt`, `plan_with_prompt`, `install_with_prompt`, `inspect_servers_with_prompt`, etc.) in `crates/application` while keeping the existing methods as thin wrappers using `TerminalPrompt`.

## Risks / Trade-offs

- **[Older Windows OpenSSH `SSH_ASKPASS` behavior]** -> `SSH_ASKPASS_REQUIRE=force` requires OpenSSH 8.4+ (standard on modern Windows 10/11, macOS, and Linux). Mitigation: also set `DISPLAY=vpn-access` and detach the child from the console/TTY (`CREATE_NO_WINDOW` / `setsid`), which triggers `SSH_ASKPASS` even on OpenSSH < 8.4; if `ssh` is missing or exits immediately with an auth error, surface a clear plain-language remediation message.
- **[Browser fails to open automatically on minimal Linux desktops]** -> `xdg-open` may fail or be absent. Mitigation: catch browser-open failures non-fatally, print the authenticated URL clearly in stdout if attached, and support `--no-open`.
- **[Idle shutdown prematurely closes server during long password entry or reading]** -> Mitigation: pause idle shutdown countdown whenever any SSE stream is open, an operation is running, or an auth prompt is pending, and only count down after all SSE/heartbeat connections drop for 30s.
- **[Raw technical errors leaking into UI]** -> Mitigation: map common failures (wrong password, unreachable host, port closed, missing IPv6, missing `/dev/net/tun`, non-x86-64 architecture, missing `ssh` binary) to clear RU/EN messages with concrete next actions, placing original error chains behind an expandable "Technical details" toggle.
