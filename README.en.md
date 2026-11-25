# VPN Access

[Русский](README.md) · **English**

A personal VPN on two VPSs. Devices connect to A in Russia over IPv4. Russian destination IPs exit through A and other destinations through B abroad. The macOS, Windows and Linux app sets up both servers over SSH and shares access by QR code or file.

[Download a main build](https://github.com/nullhtp/two-vps-vpn/actions/workflows/rust-containers.yml?query=branch%3Amain+event%3Apush) · [Operations and backups](docs/operations.en.md)

![VPN Access home screen with server setup, device access and route checks](docs/images/home-en.png)

## First run

1. Prepare two x86‑64 Intel/AMD Linux VPSs with public IPv4 and IPv6, TUN, and root or sudo access. Use Ubuntu for automatic Docker installation. The two servers must be able to reach each other over IPv6.
2. Open the latest successful run on the builds page. Under **Artifacts**, download the **native-** bundle for your OS and processor. Extract the ZIP, then extract the archive inside. Open `Open VPN Access.command` on macOS or `VPNAccess.exe` on Windows. On Linux run `./VPNAccess`.
3. Choose **Set up servers**, enter the IP and SSH login for A and B, review the ports and confirm. OpenSSH prompts for passwords on your computer. Press **L** to switch languages.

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

Choose **Add a device** to create a personal profile. Send the file to its owner or show the QR code from **Devices**. In AmneziaVPN, tap **+** and import the profile. Choose **Add a batch** for several devices. Each gets a separate key you can revoke individually.

From a source checkout run `./vpn` (on Windows use `VPN Access.cmd`). Building from source requires Rust 1.94 or newer. [Build and test](docs/operations.en.md#from-source)
