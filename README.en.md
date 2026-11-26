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

This is the **Direct entry** route. **Look up a website** shows the exit for each destination IP. **Original entry** terminates the VPN on B and also supplies a backup profile that connects directly to B.

## Share access

Choose **Add a device**, then **Show QR** or **Save .conf…**. Enter a path or press **?** to browse folders. In AmneziaVPN, tap **+** and import the profile. Open **Devices** to save another copy or see the last handshake.

Choose **Add a batch** to save several profiles in one folder. Each device gets a separate key. If issuance stops, the app shows which files were saved and lets you retry the remaining devices.

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
