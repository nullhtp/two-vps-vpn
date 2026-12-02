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

1. Prepare two x86‑64 Intel/AMD Linux VPSs with public IPv4 and IPv6, TUN, and root or sudo access. Use Ubuntu for automatic Docker installation. The two servers must be able to reach each other over IPv6.
2. Download the archive for your computer from the table above and extract it in full. Open `Open VPN Access.command` on macOS or `VPNAccess.exe` on Windows. On Linux run `./VPNAccess`.
3. In the browser window that opens, click **Set up my VPN**. Enter the IP address and password for **Server A (Russia)** and **Server B (abroad)** — or click **Paste from hosting email** to autofill fields from a hosting email snippet. Login (`root`), SSH port (`22`), and SSH config path live under **Advanced settings**.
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

This is the default **Smart mode** (direct local access, international sites via B). Open **Check website** to see visually which server a domain uses. Under **Settings**, you can switch to **All traffic via abroad server** (routing all sites through B).

## Share access

On subsequent launches, the app opens directly on **Devices** (showing saved local profiles without SSH):

- Click **+ Add device**, enter a name, and scan the inline **QR code** in **AmneziaVPN**. For newly created devices, the dashboard watches for the phone's connection in real time. [Scan a QR code in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-qr-code/)
- To share access remotely, download the **.conf file**, download the standalone **setup card (HTML)** with AmneziaVPN app links, or copy ready-to-send chat instructions. [Open a file in AmneziaVPN](https://docs.amnezia.org/documentation/instructions/connect-via-config/)
- **Add multiple** issues separate keys from a list of names or a numbered prefix.
- Click **Refresh from server** to load gateway records and view local relative connection timestamps. Guests can be disabled via **Revoke access** with live identity verification and confirmation; the **Owner** profile is protected from revocation and lets you download owner files.
- Use **Backup** to download an encrypted `.tvpn` archive or restore one via drag-and-drop.

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
