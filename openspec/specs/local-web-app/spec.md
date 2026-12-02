# local-web-app Specification

## Purpose

Serve an offline-capable, session-authenticated local Web UI from the native desktop binary while preserving full compatibility with existing terminal and CLI workflows.

## Requirements

### Requirement: Default desktop launch opens Web UI while preserving CLI and TUI compatibility
The application SHALL open the local Web UI by default when launched interactively without a subcommand or with the `web` subcommand, while preserving the terminal UI for explicit `access` or `--tui` invocations and the line menu for non-terminal stdin.

#### Scenario: Interactive desktop launch without subcommand
- **WHEN** a user launches `VPNAccess` from an interactive session without a subcommand or `--tui`
- **THEN** the application starts the local web server and opens the session URL in the user's default browser.

#### Scenario: Explicit headless web launch
- **WHEN** a user or test runs `VPNAccess web --no-open`
- **THEN** the application starts the local web server and prints the authenticated local URL without launching a browser window.

#### Scenario: Explicit TUI launch
- **WHEN** a user or test runs `VPNAccess access` or passes `--tui`
- **THEN** the application starts the existing terminal interface or line menu without starting the web server.

#### Scenario: Piped non-terminal stdin without subcommand
- **WHEN** `VPNAccess` is invoked without a subcommand and standard input is not an interactive terminal
- **THEN** the application runs the existing line-based menu on standard input/output.

### Requirement: Localhost server enforces session authentication and origin isolation
The local web server SHALL bind exclusively to loopback (`127.0.0.1`), enforce single-session token authentication with `SameSite=Strict` cookies and CSRF token headers, reject untrusted `Host` or `Origin` headers, and serve strict offline-only Content-Security-Policy headers.

#### Scenario: Session establishment and CSRF protection
- **WHEN** the browser opens the initial launch URL containing the ephemeral session token
- **THEN** the server exchanges it for an `HttpOnly; SameSite=Strict` session cookie and per-session CSRF token required on all mutating API requests.

#### Scenario: Unauthenticated or cross-origin request rejected
- **WHEN** an API request arrives without a valid session/CSRF token or with a non-loopback `Host` or mismatched `Origin` header
- **THEN** the server rejects the request with HTTP 403 and performs no state mutation.

#### Scenario: Offline Content-Security-Policy
- **WHEN** the browser loads the Web UI document and assets
- **THEN** all HTML, CSS, scripts, and SVG graphics are served locally from the binary with `default-src 'self'` and zero external network requests.

### Requirement: Graceful lifecycle and automatic shutdown
The local web server SHALL shut down cleanly when the user quits from the Web UI or after all browser clients disconnect beyond a grace period.

#### Scenario: User quits from Web UI
- **WHEN** the user activates the Quit action in the Web UI
- **THEN** the browser shows a closed-session notice and the local server terminates cleanly.

#### Scenario: Browser tabs closed
- **WHEN** all active browser tabs close and no heartbeat or event stream reconnects within the idle grace window (and `--no-open` is not set)
- **THEN** the server shuts down cleanly without leaving a background process running.

### Requirement: Accessible consumer-grade bilingual UI
The Web UI SHALL support full Russian and English localization with instant persisted switching, responsive light and dark color themes, and plain-language copy that hides internal diagnostics behind expandable details.

#### Scenario: Instant bilingual switch persisted across restarts
- **WHEN** the user toggles the UI language between Russian and English
- **THEN** all visible labels, instructions, and server-rendered feedback update immediately and the preference persists in local state.

#### Scenario: Responsive theme and plain-language errors
- **WHEN** the Web UI renders on a wide desktop window or narrow screen in light or dark system mode
- **THEN** the layout adapts without horizontal overflow, uses human-readable wording by default, and places raw technical details inside an expandable disclosure.
