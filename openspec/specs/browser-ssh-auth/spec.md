# browser-ssh-auth Specification

## Purpose

Mediate SSH passwords, host-key trust, key passphrases, and administrator prompts inside the Web UI, parse hosting-provider emails, and optionally enroll a dedicated app SSH key so everyday management needs no terminal interaction.

## Requirements

### Requirement: Terminal-free SSH and sudo authentication via Web UI
The application SHALL route SSH passwords, key passphrases, first-time host-key confirmations, and `sudo` administrator prompts to an interactive dialog in the browser without blocking on or falling back to a terminal prompt.

#### Scenario: Server requests SSH password or key passphrase
- **WHEN** connecting to server A (Russia) or server B (abroad) requires an SSH password or key passphrase
- **THEN** the Web UI displays a masked input dialog identifying the target server with a show/hide password toggle and forwards the submitted secret to OpenSSH.

#### Scenario: First connection to an unknown server
- **WHEN** OpenSSH encounters an unverified host key fingerprint during a Web UI action
- **THEN** the Web UI displays a clear server-trust confirmation prompt (with the fingerprint available under technical details) and lets the user trust or cancel.

#### Scenario: Non-root user requires sudo password
- **WHEN** a non-root server login triggers a `sudo` password prompt
- **THEN** the Web UI prompts for the administrator password for that server and completes the session without exposing a terminal.

#### Scenario: User cancels or enters a wrong password
- **WHEN** the user cancels an authentication dialog or authentication fails
- **THEN** the pending SSH operation terminates cleanly, returns focus to the triggering screen with a plain-language message, and never writes secrets to logs or disk.

### Requirement: One-time app SSH key enrollment during setup
The application SHALL support generating a private app-managed SSH key and optionally installing its public key on both servers during setup so subsequent operations connect without re-entering server passwords.

#### Scenario: Passwordless future management enabled during setup
- **WHEN** a user keeps the default "Remember access with a secure key" option enabled during setup
- **THEN** the application generates a private SSH key in restricted local storage, authorizes it on servers A and B during setup, and uses it automatically on later connections.

#### Scenario: App key missing or rejected on a server
- **WHEN** the app-managed key is absent (such as on a newly restored computer) or rejected by a server
- **THEN** the application falls back to existing SSH keys/agent or prompts the user in the browser without failing silently.

### Requirement: Smart paste for hosting provider emails
The Web UI SHALL parse pasted hosting-provider credential text into the server's address, login, SSH port, and password fields for user review before connecting.

#### Scenario: User pastes a hosting email snippet
- **WHEN** a user pastes unstructured text containing an IPv4 address, username, optional port, and password into a server card's smart-paste input
- **THEN** the parser pre-fills the matching fields on that server card without saving the password to disk.
