# terminal-navigation Specification

## Purpose

Give people a predictable way to find their devices, operate each screen, and return to what they were doing.

## Requirements

### Requirement: Home follows setup state

The interactive app SHALL offer setup and restore on first launch and open Devices for a configured or successfully restored pair. Devices SHALL identify the active profile group and offer Add device.

#### Scenario: First launch

- **WHEN** a user opens the app with no configured pair
- **THEN** the home screen offers Set up two servers and Restore a backup.

#### Scenario: Return to a configured VPN

- **WHEN** a user launches the app with a configured pair or finishes restoring one
- **THEN** Devices opens in the active group, including an Add device action when the list is empty.

### Requirement: Consistent keyboard controls

Interactive screens SHALL expose actions in the selected UI language. Arrow keys move through choices, Enter activates the focused choice, and Esc steps back from a child screen. Users SHALL be able to complete actions through visible controls, including folder selection and cancellation.

#### Scenario: Find secondary tools

- **WHEN** a user navigates from Devices using the visible controls in English or Russian
- **THEN** they can reach batch issuance, VPN diagnostics, website lookup, server setup, profile group selection, backup, restore, language selection, and exit.

#### Scenario: Choose a destination

- **WHEN** a user opens the folder picker, changes directories, and presses Esc
- **THEN** the preceding screen returns with its previous values and focus, and no export starts.

### Requirement: Selection survives layout changes

The interactive app SHALL keep the selected device and its actions accessible in a split layout on wide terminals and a separate details screen on narrow terminals.

#### Scenario: Return to the same phone

- **WHEN** a user selects a saved phone, opens Show QR, returns, and dismisses its details
- **THEN** the device list has focus on that same phone.

#### Scenario: Resize while viewing a device

- **WHEN** a user narrows or widens the terminal with a device selected
- **THEN** its identity, available actions, and a way back remain visible or reachable by scrolling.

### Requirement: Tunnel health on Devices

Devices SHALL offer Check connection for the server pair and show the latest check result with its time. Before a check runs it SHALL identify the tunnel as unchecked.

#### Scenario: One server cannot be reached

- **WHEN** a user checks the pair and only one gateway responds
- **THEN** Devices shows that the tunnel could not be verified and offers details and retry while saved devices remain accessible.
