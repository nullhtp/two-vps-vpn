# Operating the VPN

[Home](../README.en.md) · [Русский](operations.ru.md)

| Task | Command in the extracted application folder |
| --- | --- |
| Check both gateways and the IPv6 handshake | `./VPNAccess check` |
| Look up a site's exit | `./VPNAccess route example.org` |
| Issue a profile | `./VPNAccess share "Phone"` |
| Issue five separate keys | `./VPNAccess share-batch --prefix Family --count 5` |
| Save a batch in a chosen folder | `./VPNAccess share-batch --prefix Family --count 5 --output-dir "./VPN profiles"` |
| List devices or revoke a key | `./VPNAccess users` · `./VPNAccess revoke "Phone"` |
| Choose a group for new profiles | `./VPNAccess select --group direct` or `--group original` |

In PowerShell use `.\VPNAccess.exe`. The sharing command prints the path to the recipient's files. The primary profile in the `direct` group terminates the VPN on A. With `original`, A forwards the incoming encrypted connection to B over IPv6 and B decrypts it. Both groups send traffic destined for Russian IPs out through A and all other traffic through B. A separate B profile can reach B directly over IPv4. Destination countries come from the IP database. [DB-IP Country Lite, CC BY 4.0](https://db-ip.com/db/download/ip-to-country-lite)

`share` and `share-batch` print each completed path to stdout and progress to stderr. Retrying the same names uses their existing keys. For the next five devices, use `--prefix Family --start 6 --count 5`. The **Add a batch** menu finds available numbers automatically. After an error you can retry from the first unsaved file or save the whole set to another folder. For owner profiles, `install --output-dir FOLDER` creates separate `direct` and `original` directories.

## Devices in the browser

**Devices → Sync** checks the tunnel and server versions and reads peers from the selected group's gateway. RX and TX are bytes received and sent by that gateway over AmneziaWG. Older nodes may report only the last handshake. The browser can sync silently at startup once this computer has recorded successful app-key enrollment on both servers. After a restore or an upgrade from an older desktop, run setup with **Remember access with a secure key** to enable it. Manual sync can prompt for SSH credentials.

- Use **Copy vpn:// key** to import a guest directly into AmneziaVPN. **Copy message** includes the credential when **Include key in message** is selected. Saved QR codes and downloads work offline.
- New guests on an updated node also receive their own VLESS/REALITY credential for XHTTP over TCP. If UDP is blocked, import the TCP tab’s QR code, link, or `Xray.txt` into a compatible client. The HTML setup card includes the same fallback. Older AmneziaWG profiles keep working. To add TCP to a locally held guest after a server update, run `./VPNAccess share "Phone"` again with its existing name and group. Changing guest access restarts Xray and can briefly interrupt active TCP sessions.
- Choose **Multiple** for a list of names or a numbered prefix. The suggested start follows the largest known number for that prefix in the group. After issuance, **Download all (.zip)** saves one folder per guest with `VPN.conf`, `Setup.html`, and `Xray.txt` when available. The ZIP contains usable credentials in plain text.
- For a guest known only to the gateway, restore its backup to keep the current key. To replace it, choose **Reissue key**, check the verified identity, confirm, and deliver the new profile. **Revoke** removes a guest’s access to both protocols. The **Owner** card offers personal QR codes, `AmneziaVPN.conf` for AmneziaVPN, `AWG31.conf` for native AmneziaWG 3.1, and `Xray.txt` for TCP.

## Setup and settings

On fresh Debian 12 (Bookworm) or 13 (Trixie), setup installs Docker Engine and the Compose plugin from Docker's signed APT repository. Ubuntu uses distribution packages. A supported x86‑64 Linux host with working Docker and Compose can use the existing installation. Select **Settings → Re-run setup** to change an endpoint or its SSH settings. **Advanced VPN settings** accepts a REALITY domain for a new deployment, with `www.wikipedia.org` as the default. Review the domain and endpoints before starting installation.

- **Client DNS** saves a selection for this server pair. Choose Cloudflare / Google (`1.1.1.1, 8.8.8.8`), AdGuard DNS (`94.140.14.14, 94.140.15.15`), or one to three comma-separated IPv4 addresses. Newly issued and re-exported AmneziaWG profiles use it. Reimport a profile to apply it on a device already connected.
- Under **Monitoring alerts**, use **Check alert settings** to see enabled status, consecutive failures and active incidents on A and B. To enable or change the destination, select **Enable alerts on both servers**, enter the HTTPS webhook URL and save. Clear the checkbox and save to disable alerts on both.
- Under **Server versions**, use **Sync** to compare A and B with the bundled image. When an older version appears, confirm **Update servers** to load the image and restart services with existing device keys. **Stop VPN servers** asks for confirmation, disconnects clients and keeps the volumes and keys on both servers. Run setup again to resume.

In the terminal interface (`./VPNAccess --tui`), **Servers → Check tunnel** shows SSH access, gateway state and the last handshake. For scripts, if one server is unreachable, `status` and `check` print the responding gateway's JSON to stdout, diagnostics to stderr and exit with a nonzero code.

## What to back up

- **On the computer**, open **Backup** in the browser. The encrypted `.tvpn` archive includes saved guest AmneziaWG and VLESS credentials, owner profiles, the pair's DNS selection and controller settings. Use the same password to restore it. If your SSH aliases need a separate configuration file, select its local path during restore or run `./VPNAccess backup-restore copy.tvpn --ssh-config ./ssh.conf`.
- **On each VPS**, privately back up `/opt/vpn-access-containers` and the Compose volumes `vpn-access-v2_state` and `vpn-access-v2_xray-config`. Restore A's copy to A and B's to B. Existing device profiles rely on the original keys and public ports.

In the terminal interface, open **Restore a backup** and choose **Enter path** or **Choose file**. The list opens in the folder of the last archive you saved or restored. The app checks the file format before asking for SSH settings and the password, then verifies integrity during decryption.

The menu picks up the restored pair immediately. If an older version restored the files but still asks for setup, restore that archive again. For an older backup with multiple possible pairs, the app lists the addresses so you can select A and B. The archived language applies when this computer has no saved language preference.

In each stack, `gateway` runs the Rust agent, AmneziaWG and routing, `xray` serves VLESS/REALITY over XHTTP, and `relay` runs NGINX. Run `./VPNAccess rollback` to stop both stacks and retain the volumes. Running setup again with the same image brings them back. A deployment migrated from host services has its own saved rollback procedure for reactivating those services.

## From source

Install Rust 1.94+ with Cargo and the OpenSSH client. From the repository root, run `./vpn` on macOS or Linux, or `VPN Access.cmd` on Windows. To install on the VPSs, pass the matching server image with `./vpn web --image /path/to/VPN-Node-linux-x64.tar.gz`. Keep `VPN-Node-linux-x64.tar.gz.sha256` beside it. Run `./vpn --tui` for the terminal interface. [Terminal welcome screen](images/home-en.png)

### Checks before committing

Run the formatter check, Clippy, the Rust tests and the packaging tests for all six platforms from the repository root. Rustup selects the same Rust toolchain locally and in CI. CI runs the packaging tests with Python 3.12. [Rust version and components](../rust-toolchain.toml)

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
python3 -B -m unittest discover -s tests -p "test_*.py"
```

### Web UI changes

The React and TypeScript sources are in `crates/desktop/web-app`. Cargo embeds the built files from the adjacent `crates/desktop/web` directory. After editing the UI, rebuild it with Node.js 22+ and npm. Commit the updated sources and generated files together.

```sh
cd crates/desktop/web-app
npm ci
npm run build
```

### Server image

On x86‑64 Linux, install Python 3.12+, Docker, the `x86_64-unknown-linux-musl` Rust target, musl-tools and curl. From the repository root, run `python3 containers/build_image.py --output VPN-Node-linux-x64.tar.gz` to create the image and its checksum file. The build also works with a custom Cargo output directory set via `CARGO_TARGET_DIR`. The CI lab starts two disposable servers in Docker and tests both protocols, IPv4 and IPv6 exits, profile issuance and revocation, and rollback. [Lab commands](../.github/workflows/rust-containers.yml)
