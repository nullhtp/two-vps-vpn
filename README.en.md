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
3. Choose **Set up two servers**, enter the IP and SSH login for A and B, review the ports and confirm. OpenSSH prompts for passwords locally. The app shows the image transfer for each server and the result of the A ↔ B connection check. Press **L** to switch languages.
4. After setup, press **Enter · Connect a device** and give it a name. If you already have a VPN and an encrypted backup, choose **Restore a backup** on the first screen.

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

After setup, press **Enter** on the home screen to **Add a device**. Give it a name and choose how to share access.

- **Phone nearby**. Open the QR, scan it in AmneziaVPN and tap **Connect**. The app waits up to 30 seconds for a handshake. Press **Enter** or **Esc** to return to the profile. [Scan a QR code in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-qr-code/)
- **Send access**. Enter a path for the `.conf` or press **?** to browse folders. Send the profile and the text instructions saved alongside it. [Open a file in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-config/)
- **Several devices**. Choose **Add a batch** to preview the names. If `Family-01` and `Family-02` already exist, you can create `Family-03` and `Family-04` with separate keys or save the first two profiles again.

**Devices** opens the profiles saved on this computer, even without SSH. Select a device to share it again, or press **R** for connection status and revocation. **Check VPN** shows each server's status, the time checked and the A ↔ B tunnel. Open **Servers** to change groups or run setup again.

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
