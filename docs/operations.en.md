# Operating the VPN

[Home](../README.en.md) · [Русский](operations.ru.md)

| Task | Command in the extracted application folder |
| --- | --- |
| Check both gateways and the IPv6 handshake | `./VPNAccess check` |
| Look up a site's exit | `./VPNAccess route example.org` |
| Issue a profile | `./VPNAccess share "Phone"` |
| Issue five separate keys | `./VPNAccess share-batch --prefix Family --count 5` |
| List devices or revoke a key | `./VPNAccess users` · `./VPNAccess revoke "Phone"` |
| Choose a group for new profiles | `./VPNAccess select --group direct` or `--group original` |

In PowerShell use `.\VPNAccess.exe`. The sharing command prints the path to the recipient's files. The primary profile in the `direct` group terminates the VPN on A. With `original`, A forwards encrypted traffic to B over IPv6. A separate B profile can reach B directly over IPv4. Destination countries come from the IP database. [DB-IP Country Lite, CC BY 4.0](https://db-ip.com/db/download/ip-to-country-lite)

## What to back up

- **On the computer**, choose **Encrypted backup → Export**. The encrypted archive contains profiles, device keys and controller settings. Use the same password to restore it.
- **On each VPS**, privately back up `/opt/vpn-access-containers` and the Compose volumes `vpn-access-v2_state` and `vpn-access-v2_xray-config`. Restore A's copy to A and B's to B. Existing device profiles rely on the original keys and public ports.

In each stack, `gateway` runs the Rust agent, AmneziaWG and routing, `xray` serves VLESS/REALITY over XHTTP, and `relay` runs NGINX. Run `./VPNAccess rollback` to stop both stacks and retain the volumes. Running setup again with the same image brings them back. A deployment migrated from host services has its own saved rollback procedure for reactivating those services.

## From source

- Install Cargo, Rust 1.94+ and OpenSSH. Run `./vpn` from the repository root. For VPS installation, pass the server image with `./vpn access --image /path/to/VPN-Node-linux-x64.tar.gz`. Put the matching `.sha256` file from the build next to it.
- Run `cargo test --locked --workspace` to test the Rust workspace. On x86‑64 Linux, build the server image with `python3 containers/build_image.py --output VPN-Node-linux-x64.tar.gz`. This requires Python 3.12+, Docker, the `x86_64-unknown-linux-musl` Rust target, musl-tools and curl.
- CI connects to two disposable VPSs over SSH and tests both protocols, IPv4 and IPv6 exits, profile issuance and revocation, and rollback. [Lab commands](../.github/workflows/rust-containers.yml)
