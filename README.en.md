# VPN Access

[Русский](README.md) · **English**

A personal VPN on two VPSs. Devices connect to A in Russia over IPv4. Russian destination IPs exit through A and other destinations through B abroad. The macOS, Windows and Linux app sets up both servers over SSH and shares access by QR code or file.

## Download

| System | Intel / AMD (x64) | ARM64 |
| --- | --- | --- |
| macOS | [Mac with Intel](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-x64.tar.gz) | [Mac with Apple silicon](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-arm64.tar.gz) |
| Windows | [Windows x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-x64.zip) | [Windows ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-arm64.zip) |
| Linux | [Linux x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-x64.tar.gz) | [Linux ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-arm64.tar.gz) |

[Latest release](https://github.com/nullhtp/two-vps-vpn/releases/latest) · [SHA-256 checksums](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/SHA256SUMS) · [Operations and backups](docs/operations.en.md)

![VPN Access first run with options to set up two servers or restore a backup](docs/images/home-en.png)

## First run

1. Prepare two x86‑64 Intel/AMD Linux VPSs with public IPv4 and IPv6, TUN, and root or sudo access. Use Ubuntu for automatic Docker installation. The two servers must be able to reach each other over IPv6.
2. Download the archive for your computer from the table above and extract it in full. Open `Open VPN Access.command` on macOS or `VPNAccess.exe` on Windows. On Linux run `./VPNAccess`.
3. Choose **Set up two servers**. Select each address with the arrow keys and press **Enter** to edit it. Expand its **SSH** entry to change the login or port. Choose **Check addresses and review**, inspect **Port details** if needed, then select **Start installation**. OpenSSH prompts for passwords locally.
4. The result shows whether the tunnel between the servers was verified. Choose **Connect first device** to issue access, or **Check tunnel** to check again. To use an existing installation, choose **Restore a backup** on the first screen.

## How traffic flows

```mermaid
flowchart LR
    D["Phone or computer"] -->|"VPN over IPv4"| A["A · Russia"]
    A -->|"Russian IP"| R["Site sees A's IP"]
    A -->|"Encrypted tunnel over IPv6"| B["B · abroad"]
    B --> W["Site sees B's IP"]
```

This is the **Direct entry** route. Enter a domain in **Look up a website** to see whether the site will see the IP of A in Russia or B abroad. When the domain's addresses use different exits, the app shows the route for each. **Original entry** terminates the VPN on B and also supplies a backup profile that connects directly to B.

## Share access

On the installation result screen, choose **Connect first device** and enter its name. On later launches, the app opens **Devices** for the selected profile group. Press **Tab** to focus actions and choose **Add device**. If the name already exists, choose **Open existing device** to reuse its profile.

- **Show QR code** opens a local page. Scan each code in AmneziaVPN and tap **Connect**. For a newly issued phone, the terminal shows the connection check. Press **Esc** to leave the wait. [Scan a QR code in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-qr-code/)
- **Save file with instructions** shows the destination. Select **Save**, **Browse folders**, or **Edit path**. Send the saved configuration and guide to the recipient. **Open folder** takes you to the files immediately. [Open a file in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-config/)
- **Add a batch** lets you review the proposed names and issue separate keys for several devices.

To show a QR again, select the saved phone with the arrow keys, press **Enter**, then choose **Show QR code**. Back in the terminal, press **Esc** to return to the card and **Esc** again to return to the same phone in Devices. Local sharing works offline.

Choose **Refresh devices** to see gateway entries. A device card shows its last observed handshake. **More actions → Revoke access** verifies the guest on the gateway and asks for confirmation by name. The **Owner** entry offers profile export. Open **Servers** to look up a website, change profile groups or run setup again.

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
