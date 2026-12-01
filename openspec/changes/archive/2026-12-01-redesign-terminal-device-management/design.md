# Design

## Context

The Ratatui home screen in `crates/desktop/src/tui.rs` returns to line input after the user picks an action. The device list then switches between local and gateway data. A saved `DeviceProfile` can export or produce a QR offline, including for older backups where only a directory ID is known. A live row carries the gateway public key. These two views have different evidence about the same device.

## Goals / Non-Goals

Keep focus, selection, and form drafts across interactive screens. Reuse the Rust application layer, existing SSH authentication, and packaged launchers across macOS, Windows, and Linux. A graphical desktop client, VPN protocol changes, and a new persistent profile format are outside this design.

## Decisions

### Put the device and its actions on one screen

Use the existing deployment and endpoint checks to choose between first-run actions and Devices. The configured view below shows an example after a successful check. The operator can move focus to any bracketed action.

```text
Devices                 Servers                 Settings
Group: VPN on A         Tunnel verified 5 min ago   [Check tunnel]

Devices                 Anna's phone
[Add device]            Saved on this computer
> Anna's phone          Last handshake 2 min ago
  Laptop                [Show QR code]   [Save file with instructions]
                        [Check device connection]   [More actions]

Arrows  Move            Enter  Open             Esc  Back
```

On narrow screens, Enter on a row opens its actions and Esc restores the highlighted row and scroll position. In the split view, Enter moves focus from the row to its actions. Tab moves between regions. Use text labels for status, a distinct focus indicator, and visible Back or Cancel choices. Draw only the actions available to the selected entry. Show Add device prominently in an empty list. Put batch issuance under Devices, diagnostics, website lookup, group selection and reinstall under Servers, and backup, restore and language under Settings.

### Give the terminal one owner

Keep the interactive screen, focus and draft in the desktop layer. Read keys and resize events through a shared event loop. Choosing a device action records its originating group and selection so returning or cancelling can restore them. Keeping independent numbered submenus would leave the keyboard contract dependent on which module owns stdin.

Use the screen flow when both input and output are terminals. Keep the line-based adapter for piped input and route explicit CLI subcommands through their existing command handlers. Delegate OpenSSH, sudo and backup password prompts to their current credential readers. Suspend raw mode and rendering for the prompt, restore them on every exit path, and resume the same view. Show progress between prompts and avoid competing readers during authentication.

### Keep local availability and live observations distinct

Populate Devices from the active group’s saved profiles first. Fetch device or tunnel data on an explicit action, plus the existing connection check for a newly issued phone at QR handoff. Keep read results in memory for the session, scoped to the pair and group where applicable. A new session starts unchecked. A failed refresh displays the latest failure and dates any previous successful observation. Use the existing two-server verification rules for the tunnel. A device handshake conveys a last-seen time.

Reconcile local and live rows by stable identity. Preserve the stored directory ID for legacy profiles whose display name was generated. Where both sources have keys, require matching public keys before associating status or issuing a destructive action. For an unverifiable saved row, keep local sharing and direct the operator to the refreshed gateway entry for live actions. Before confirming revocation resolve the expected identity again, and pass that key through the existing revoke request so a concurrent replacement cannot be removed. Keep owner export separate.

### Finish each sharing path at a useful result

Reuse the existing local browser QR page with ordered codes and scanning instructions. Keep a device-specific screen in the terminal with the QR path, connection status and Back action. A user can dismiss a pending wait. A live check for a saved profile is opt-in. If the browser fails to open, display the local path and offer to retry.

For file sharing, select the remembered destination by default and expose Browse and Save as focusable actions. Report which files were written, then focus Open folder. If only the guide fails, show the available instructions alongside the configuration path. Export currently falls through to the common handshake wait in `tui/profiles.rs`. Return directly to the export result instead.

### Keep a setup draft through review and retry

Use one scrollable form with Entrance server A (Russia) and Exit server B (abroad). Keep both addresses in the form and put login and port under each server’s SSH settings. Run preflight on the draft. Attribute identifiable errors to the server or field, keep pair-wide errors on the form, and preserve draft values. Show the planned endpoints, expandable ports, Edit and Start installation. Editing invalidates the reviewed plan and its SSH session. Re-run preflight before installation.

Use the existing install events to show the current operation and its server. Carry the final verified or pending tunnel result to the completion screen. Offer Connect first device, Check tunnel when needed, and access to owner export. Retry partial installations through the existing installer using its current state.

## Risks / Trade-offs

- A refresh can reorder devices while details are open. Restore focus by identity, fall back to the device list if the entry disappeared, and explain the change.
- A terminal can resize while SSH owns input. Restore the terminal and recompute layout before drawing the saved screen.
- The QR opens in a browser while connection status remains in the terminal. Identify the same device in both places and keep its status visible when the operator returns.
- Longer Russian labels can hide actions in a narrow layout. Wrap or scroll the action list and test focus visibility in both languages.

## Migration Plan

Ship the UI using the existing state directory, profile groups and backup readers. Exercise a fresh installation and an older restored profile as release checks. The previous binary can read the same state if the interactive UI needs to be rolled back.
