# VPN Access

[Русский](README.md) · **English**

A personal VPN on two servers. A phone or computer connects over IPv4 to **server A in Russia**. With a direct-exit profile, Russian IP destinations see A’s address. All other public destinations see the address of **server B abroad**.

[Download for macOS, Windows or Linux](https://github.com/nullhtp/two-vps-vpn/releases/latest) · [Operations guide](docs/operations.en.md) · [Test the Rust edition with Docker Compose](docs/container-stack.en.md)

![VPN Access home screen in English, with “Set up my VPN on two servers” selected.](docs/images/home-en.png)

## First launch

1. **Prepare two VPSs.** Have each server’s IP, SSH username and password or key ready. A fresh install requires Ubuntu 22.04 or 24.04 on Intel/AMD x86-64, administrator access, TUN and public IPv4 and IPv6 addresses. The servers must be able to reach each other over IPv6.
2. **Extract the downloaded archive.** On macOS open `Open VPN Access.command`. On Windows open `VPNAccess.exe`. On Linux run `./VPNAccess`. Press **L** on the home screen to open **Language / Язык**.
3. **Choose “Set up my VPN on two servers”.** Enter the details for A and B. The wizard shows the ports, installs the VPN and checks internet access.

<details>
<summary>See the server setup screen</summary>

![The first setup step has fields for each server’s IPv4 address, SSH login and port.](docs/images/setup-en.png)

</details>

To launch the menu from source on macOS or Linux, use the command below. It requires Python 3.9+, Git and a GitHub CLI account with access to this repository.

```sh
gh repo clone nullhtp/two-vps-vpn && ./two-vps-vpn/vpn access
```

## How traffic flows

```mermaid
flowchart LR
    D["Phone or computer"] -->|"VPN over IPv4"| A["Server A · Russia"]
    A -->|"Russian IP"| R["Site sees server A’s IP"]
    A -->|"Other IP · encrypted link over IPv6"| B["Server B · abroad"]
    B --> W["Site sees server B’s IP"]
```

To use the route shown above, open **Backup and maintenance → Routing profiles → Install separate profiles**. Choose **Connect this computer** and import the new `A-AmneziaVPN.conf` once. If your network blocks UDP, use the Xray link in `A-Xray.txt`.

Original profiles terminate on B, so their path to Russian destinations goes through A → B → A. Choose **Which exit does a website use?** to check a particular site. Routing uses its IP address, including for `.ru` domains. [DB-IP country database](https://db-ip.com/db/download/ip-to-country-lite)

## Give someone access

| Devices | What to do |
| --- | --- |
| One phone or computer | Choose **Give someone access** → enter a device name → **Show QR** or **Export file**. In AmneziaVPN on that device, tap **+**, scan the code or import the file, then tap **Connect**. |
| Several devices | Choose **Create profiles in bulk** → paste the names or choose a prefix and count. Each device gets its own key. |
| Revoke a device | Open **Devices** → choose its name → **Revoke access**. |

Share each file or QR code privately with its recipient. Give your phone and laptop separate profiles so they can connect at the same time.
