# device-access-management Specification

## Purpose

Let an operator issue a profile, share a saved copy, check a device, and revoke the intended guest’s access from its details.

## Requirements

### Requirement: Saved devices open offline

Devices SHALL list saved profiles for the active group without requiring SSH. Each guest’s details SHALL distinguish local file availability from the most recent observed handshake and offer a live check. Users SHALL be able to refresh the list to discover devices present only on the gateway.

#### Scenario: Reopen a saved QR while offline

- **WHEN** a user opens a saved guest profile while the gateway is unreachable
- **THEN** Show QR and Save file work with the local profile, and the screen identifies the live status as unknown if no check has succeeded.

#### Scenario: A handshake was observed yesterday

- **WHEN** a live check reports a handshake from yesterday
- **THEN** the device details show when it last communicated, without claiming it is currently connected.

### Requirement: Issue one profile per device

Add device SHALL accept a device name and lead to Show QR code and Save file with instructions for the issued profile. If the name already exists, the app SHALL offer to open the existing device or enter another name.

#### Scenario: Reuse an existing phone

- **WHEN** a user enters the name of an existing guest and chooses Open existing device
- **THEN** its details open in the current group, preserving the existing key.

#### Scenario: A newly issued phone is nearby

- **WHEN** a user chooses Show QR code for the new phone
- **THEN** the app presents the QR with an AmneziaVPN scanning instruction and shows the connection check outcome, including a pending or unavailable result.
- **AND** the user can leave the wait and return to the same device.

### Requirement: Export finishes at the file destination

A successful guest export SHALL save the configuration and companion instructions, display their location, and focus Open folder. It SHALL complete without starting a device connection check.

#### Scenario: The recipient will connect later

- **WHEN** a user exports a profile for an absent recipient
- **THEN** they immediately see the saved location and can open the folder or return to the device.

#### Scenario: Only the configuration was saved

- **WHEN** the configuration is written and writing the companion instructions fails
- **THEN** the result identifies the saved file and the failed step and makes the instructions available to the user.

### Requirement: Revoke a verified guest from its details

The app SHALL offer revocation from the selected guest, fetch current gateway data, verify the guest identity, and require confirmation naming the device before revocation. The owner profile SHALL support owner export and be exempt from revocation.

#### Scenario: Cancel or confirm a verified revocation

- **WHEN** the gateway confirms the selected guest identity and the confirmation opens
- **THEN** the user sees the device name and can cancel back to it with access intact.
- **AND** explicit confirmation revokes only that identity and updates the list after success.

#### Scenario: Server unavailable or identity changed

- **WHEN** the gateway cannot be reached, the selected guest has been replaced, or its identity cannot be matched
- **THEN** the app explains why revocation cannot proceed, preserves the local profile, and offers a way to refresh live data.

#### Scenario: Owner selected

- **WHEN** a user selects the owner entry
- **THEN** the app offers owner profile export and omits the guest revocation action.
