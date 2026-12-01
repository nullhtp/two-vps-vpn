# Proposal

## Why

Showing a saved phone’s QR code starts with arrow keys at the home screen, switches to typed menu numbers, and gives Enter a different meaning on the way back. People who manage their VPN occasionally have to relearn the controls each time they share access or check a connection.

## What Changes

- Open a configured installation directly on Devices. Show saved profiles immediately and put sharing, connection checks, and revocation on the selected device.
- Use visible, focusable actions throughout the interactive terminal. Preserve the selected row when returning from an action or resizing the window.
- Put both server addresses on one setup form. Show which server needs attention, let the user review the installation, and carry the tunnel check result through to the first device.
- Give QR sharing and file export distinct endings. A nearby phone can connect while the QR is visible. A file export ends with the saved location and an Open folder action.
- Separate local profile availability, the device’s last observed connection, and the health of the link between servers. Identify which result came from a live check and when it ran.

## Capabilities

### New Capabilities

- `terminal-navigation` covers entry screens, keyboard controls, responsive layout, and access to secondary tools.
- `device-access-management` covers issuing, sharing, checking, and revoking a device profile in the interactive app.
- `interactive-server-setup` covers configuring a server pair, recovering from a failed check, reviewing installation, and connecting the first device.

### Modified Capabilities

## Impact

The change targets the Rust terminal interface in `crates/desktop`, the walkthroughs in both languages, and their screenshots. It builds on the existing profile store, SSH sessions, health reports, and sharing helpers. Both supported UI languages, existing deployments and backups, CLI commands, and piped menu input are compatibility requirements.
