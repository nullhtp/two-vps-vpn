# Container edition

[Русский](container-stack.md)

For a test installation, download the desktop artifact for your OS and **container-node-amd64** from the same **Rust and containers** workflow run. Extract them into one directory. It should contain the executable, `VPN-Node-linux-x64.tar.gz` and its `.sha256` file. On macOS or Linux, run `chmod +x VPNAccess` once if required.

Open `VPNAccess` (`VPNAccess.exe` on Windows) and choose **Set up servers**. Enter the IP, SSH username and port of each VPS. Review the selected VPN ports before installing. OpenSSH prompts for passwords on your computer. Both servers need x86-64 Linux, TUN, public IPv4 and routed IPv6. Bring a working Docker Engine with Compose v2 or use Ubuntu with permission to install Docker.

```mermaid
flowchart LR
    C[Device] -->|IPv4 · Xray or AmneziaWG| A[A containers]
    A -->|Russian destination IP| R[Russian site]
    A -->|Tunnel over IPv6| B[B containers]
    B --> W[Other destinations]
```

**Direct entry** terminates the client VPN on A. DB-IP classifies the destination address. **Original entry** relays the encrypted connection to B. Its backup profiles connect to B's IPv4. Existing installations keep serving their profiles on their original ports. Setup allocates free ports and issues separate profiles for the container stack.

Choose **Add a device** for a personal AmneziaVPN file or **Add a batch** for individually keyed devices. **Devices** offers QR sharing and revocation. Coordinate any production cutover with the server owner.

| On each VPS | Responsibility |
| --- | --- |
| `gateway` | Rust agent, AmneziaWG, country routing and NAT in the container network |
| `xray` | VLESS + REALITY over XHTTP |
| `relay` | TCP connection to the REALITY target. On A, also relays original TCP/UDP profiles to B over IPv6 |
| Host | Docker, administrative SSH and port publishing |

Manifests live in `/opt/vpn-access-containers`. Each server keeps its keys and devices in its own `vpn-access-v2_state` volume. Use `VPNAccess rollback` with the same SSH settings to stop both projects. Running setup with the same image starts them again with the saved keys. The encrypted desktop backup contains **controller files**. Recovering from loss of a VPS also requires its server volume backup.

The workspace separates the domain model and protocol (`crates/domain`), workflows (`crates/application`), SSH and filesystem adapters (`crates/platform`), desktop interface (`crates/desktop`) and container agent (`crates/node`). See the [workflow](../.github/workflows/rust-containers.yml) for the build and isolated two-VPS test. [Docker bridge documentation](https://docs.docker.com/engine/network/drivers/bridge/). [DB-IP Country Lite, CC BY 4.0](https://db-ip.com/db/download/ip-to-country-lite).
