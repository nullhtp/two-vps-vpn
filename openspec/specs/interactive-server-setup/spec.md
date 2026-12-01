# interactive-server-setup Specification

## Purpose

Help an operator configure both VPS endpoints, review the installation, and connect a first device with a clear tunnel status.

## Requirements

### Requirement: Edit the server pair together

Setup SHALL present both endpoints on one editable form, labeled by role and location. It SHALL accept IP addresses or SSH aliases and provide per-server SSH login and port settings. Correctable input and connection errors SHALL preserve the draft.

#### Scenario: Correct the second server

- **WHEN** a user enters both endpoints and the app detects an invalid port or an SSH connection failure for server B
- **THEN** it identifies server B, returns focus to the relevant field or server section for correction, and retains server A and B’s other values.

### Requirement: Review before installation

The app SHALL show both endpoints and an explicit Start installation action after preflight. It SHALL make planned ports available on demand, allow the user to edit before committing, and show progress for the approved installation.

#### Scenario: Review and revise

- **WHEN** a user opens the port details and then returns to edit an endpoint before approval
- **THEN** the form retains the pair and installation waits for approval of the revised plan.

#### Scenario: Start the reviewed installation

- **WHEN** a user activates Start installation
- **THEN** the app shows the current operation and identifies the server for server-specific work.

### Requirement: Hand off to the first device

The installation result SHALL distinguish service installation from tunnel verification and offer Connect first device. When verification is pending, the result SHALL offer Check connection for the pair.

#### Scenario: Services installed but tunnel unconfirmed

- **WHEN** installation finishes and the tunnel check is inconclusive
- **THEN** the result says the services were installed and the tunnel is unconfirmed, with actions to check again or connect a device.

#### Scenario: Connect after successful verification

- **WHEN** verification succeeds and the user selects Connect first device
- **THEN** the app reports the verified link and opens the device naming flow for the configured group.
