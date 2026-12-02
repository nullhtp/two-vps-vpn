# VPN Access

[Русский](README.md) · **English**

A personal VPN on two VPSs. Devices connect to A in Russia over IPv4. Russian destination IPs exit through A and other destinations through B abroad. The macOS, Windows and Linux app opens a guided local Web UI in your browser (with a `--tui` terminal fallback), sets up both servers over SSH, and shares access by inline QR code, `.conf` file, or a self-contained HTML setup card.

## Download

| System | Intel / AMD (x64) | ARM64 |
| --- | --- | --- |
| macOS | [Mac with Intel](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-x64.tar.gz) | [Mac with Apple silicon](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-macOS-arm64.tar.gz) |
| Windows | [Windows x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-x64.zip) | [Windows ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Windows-arm64.zip) |
| Linux | [Linux x64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-x64.tar.gz) | [Linux ARM64](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/VPNAccess-Linux-arm64.tar.gz) |

[Latest release](https://github.com/nullhtp/two-vps-vpn/releases/latest) · [SHA-256 checksums](https://github.com/nullhtp/two-vps-vpn/releases/latest/download/SHA256SUMS) · [Operations and backups](docs/operations.en.md)

## First run

These steps apply to version 2.4.0. Version 2.2.0 opens the setup menu in the terminal. [First run in 2.2.0](https://github.com/nullhtp/two-vps-vpn/blob/v2.2.0/README.en.md#first-run)

1. Prepare two x86‑64 Intel/AMD Linux VPSs with public IPv4 and IPv6, TUN, and root or sudo access. The servers must reach each other over IPv6. Setup can install Docker on Ubuntu and Debian 12/13. On other Linux distributions, install Docker Engine and the Compose plugin before setup. Detailed requirements and a step-by-step guide with screenshots are built into the app—click **How to register VPS servers** on the welcome screen or **Need servers? Step-by-step guide** on the setup screen.
2. Download the archive for your computer from the table above and extract it in full. Open `Open VPN Access.command` on macOS or `VPNAccess.exe` on Windows. On Linux run `./VPNAccess`.
3. In the browser, click **Set up my VPN**. Enter the IP address and password for **Server A (Russia)** and **Server B (abroad)**, or use **Paste from hosting email**. Under **Advanced settings** you can change the SSH login, port, and config path. For a new deployment, **Advanced VPN settings** lets you change the REALITY domain (SNI) from its default, `www.wikipedia.org`.
4. Keep **Remember access with a secure key** enabled if you want the app to enroll its own key on both servers so everyday actions need no password prompts. Any SSH password, `sudo`, or first-time server trust prompt appears directly in the browser.
5. Click **Check servers**, review the summary, and click **Start installation**. When finished, choose **Connect my first phone** (or **Check again** if tunnel confirmation is pending). To restore an existing setup, choose **Restore from backup** on the welcome screen.

> To use the classic terminal interface instead of the browser UI, run `./VPNAccess --tui` (or `./VPNAccess access`). To start the Web UI without launching a browser automatically, run `./VPNAccess web --no-open` (optionally with `--port <PORT>`).

## How traffic flows

```mermaid
flowchart LR
    D["Phone or computer"] -->|"VPN over IPv4"| A["A · Russia"]
    A -->|"Russian IP"| R["Site sees A's IP"]
    A -->|"Encrypted tunnel over IPv6"| B["B · abroad"]
    B --> W["Site sees B's IP"]
```

In **Direct connection** (`direct`, the default), A decrypts the incoming connection. In **Encrypted relay** (`original`), A forwards the encrypted connection to B for decryption. In both modes, Russian destination IPs exit through A and other destinations through B. **Check website** shows the exit for a domain. Each mode has its own device list. **Settings** shows both guest counts before you confirm a switch.

## Share access

On subsequent launches, **Devices** opens with the profiles saved on this computer. You can share them offline.

- Click **Add device**, enter a name, and scan its AmneziaWG (UDP) QR code in AmneziaVPN. The app watches for the first connection. To import the same profile on another device, use **Copy vpn:// key** or download the **.conf file**. [Scan a QR code in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-qr-code/) · [Import a profile file](https://docs.amnezia.org/documentation/instructions/connect-via-config/)
- **Copy message** copies setup instructions. Select **Include key in message** to send the credential with them. The **HTML card** works offline. If UDP is blocked, open the guest’s **VLESS/REALITY (TCP)** tab or the TCP section of the card. Scan its QR code or import the individual `vless://` link into a client with REALITY and XHTTP support.
- **Multiple** creates one key per device from a list or a numbered prefix. The app suggests the next number. **Download all (.zip)** saves a folder for each device with its `.conf`, setup card, and `Xray.txt` when available. Give each recipient only their own folder.
- **Sync** refreshes handshakes, gateway RX/TX counters, and server versions. For a guest whose key is only on the gateway, **Reissue key** verifies its identity and asks for confirmation before replacing the old key. Open **Owner** for personal QR codes and downloadable profiles.
- In **Settings**, choose client DNS, configure monitoring alerts, or update and stop the servers. **Backup** saves the profiles and DNS selection in an encrypted `.tvpn` archive. [Settings and backups](docs/operations.en.md)

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
