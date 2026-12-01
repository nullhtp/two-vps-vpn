# Tasks

## 1. Open a saved phone and return to it

- [x] 1.1 Route interactive launches in `crates/desktop` to the new screen controller and preserve the piped adapter. Exercise first launch with a terminal and run the existing `vpn-desktop` menu tests with piped input.
- [x] 1.2 Render Devices from the active group’s saved data, with an empty state and owner entry. Add a navigation test that selects a saved guest while SSH is unavailable and verifies that opening Devices makes no connection attempt.
- [x] 1.3 Add device details, visible focus, shared navigation keys, and responsive layouts. Drive the same key sequence in wide and narrow test terminals, including a resize, and assert the selected device survives the round trip.
- [x] 1.4 Open the existing local QR page from the selected device and support browser-open failure. Exercise an older restored profile offline and verify that the path is available on error and Esc returns to the same phone.
- [x] 1.5 Update the repeat-sharing walkthrough in both READMEs. Follow the documented steps using only the controls visible on screen.

## 2. Issue, export and manage guest access

- [x] 2.1 Move naming and duplicate handling into Add device. Exercise a fresh name and an existing name and verify the latter opens the saved identity without issuing a new key.
- [x] 2.2 Route a newly issued phone’s QR flow through the cancellable handshake check. Cover pending, observed and unavailable outcomes and verify that leaving the wait restores device focus.
- [x] 2.3 Implement the destination picker and export result. Test cancel, full success and guide-write failure. Assert the success view focuses Open folder and makes no connection check.
- [x] 2.4 Reconcile group-scoped local and live rows, including live-only guests and legacy names. Cover a failed refresh, a historical handshake and conflicting identities, checking local availability and live state separately.
- [x] 2.5 Wire guest revocation through a fresh identity check and named confirmation. Cover cancel, success, unreachable gateway, a key change before submission, and owner export with no revocation action.
- [x] 2.6 Update the device issuance, file transfer and revocation steps in both languages and walk through them with a saved guest and the owner entry.

## 3. Review both servers and connect the first device

- [x] 3.1 Build the bilingual pair form with editable SSH settings and field-level errors. Exercise bad input and a failed B connection and verify all other values survive correction.
- [x] 3.2 Connect preflight, port details, Edit and Start installation. Test revising an endpoint after review and verify only the newly reviewed plan can start.
- [x] 3.3 Integrate progress and hand terminal ownership to existing credential prompts. Exercise authentication success, cancellation and failure in a terminal and verify normal input, cursor and focus are restored.
- [x] 3.4 Render verified and pending installation results with first-device handoff, retry and owner export. Drive both final install events and verify that only a verified observation is presented as confirmed.
- [x] 3.5 Update the first-run instructions and screenshots for both languages. Compare each screenshot against the corresponding interactive launch.

## 4. Connect diagnostics and secondary tools

- [x] 4.1 Add tunnel status to Devices and detailed results under Servers. Test initial unchecked, verified and partial-response states with their timestamps, then switch pairs and verify old observations do not carry over.
- [x] 4.2 Route website lookup, reinstall and group selection through Servers. Exercise each visible entry point and verify that switching groups reloads the device list for the selected group.
- [x] 4.3 Route batch issuance through Devices using the shared picker and actions. Exercise a partial batch failure and retry and verify previously issued identities are preserved.
- [x] 4.4 Wire backup, restore, language and exit into the interactive controls. Exercise file-picker cancellation, invalid archive handling and successful restore into Devices, including the backup password prompt. Check keyboard reachability in both languages.
- [x] 4.5 Revise the English and Russian operations guides to match the final locations. Run `cargo test --locked --workspace` and walk through the offline QR, delayed-recipient export and first-device journeys from the normal launcher.
