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

In PowerShell use `.\VPNAccess.exe`. The sharing command prints the path to the recipient's files. The primary profile in the `direct` group terminates the VPN on A. With `original`, A forwards encrypted traffic to B over IPv6. A separate B profile can reach B directly over IPv4. Destination countries come from the IP database. [DB-IP Country Lite, CC BY 4.0](https://db-ip.com/db/download/ip-to-country-lite)

`share` and `share-batch` print each completed path to stdout and progress to stderr. Retrying the same names uses their existing keys. For the next five devices, use `--prefix Family --start 6 --count 5`. The **Add a batch** menu finds available numbers automatically. After an error you can retry from the first unsaved file or save the whole set to another folder. For owner profiles, `install --output-dir FOLDER` creates separate `direct` and `original` directories.

Use **Servers → Check tunnel** for SSH access, gateway state and the last handshake on A and B. Use **Check again** to refresh the result. Devices shows the latest tunnel check for the current pair. **Refresh devices** reads the gateway list. Open a guest and choose **More actions → Revoke access** to confirm revocation. Local QR and file sharing work offline. If one server is unreachable, `status` and `check` print the responding gateway's JSON to stdout, diagnostics to stderr and exit with a nonzero code.

To change an endpoint, open **Servers → Run setup again**. Edit the address or its SSH settings, review the new plan, then select **Start installation**. At a sudo password prompt, press **Ctrl+D** on an empty line to return to the form with both addresses intact.

## What to back up

- **On the computer**, choose **Settings → Save backup**. The encrypted archive contains profiles, device keys and controller settings. Use the same password to restore it. If your SSH aliases need a separate configuration file, select its local path during restore or run `./VPNAccess backup-restore copy.tvpn --ssh-config ./ssh.conf`.
- **On each VPS**, privately back up `/opt/vpn-access-containers` and the Compose volumes `vpn-access-v2_state` and `vpn-access-v2_xray-config`. Restore A's copy to A and B's to B. Existing device profiles rely on the original keys and public ports.

In **Restore a backup**, choose **Enter path** or **Choose file**. The list opens in the folder of the last archive you saved or restored. The app checks the file format before asking for SSH settings and the password, then verifies integrity during decryption.

The menu picks up the restored pair immediately. If an older version restored the files but still asks for setup, restore that archive again. For an older backup with multiple possible pairs, the app lists the addresses so you can select A and B. The archived language applies when this computer has no saved language preference.

In each stack, `gateway` runs the Rust agent, AmneziaWG and routing, `xray` serves VLESS/REALITY over XHTTP, and `relay` runs NGINX. Run `./VPNAccess rollback` to stop both stacks and retain the volumes. Running setup again with the same image brings them back. A deployment migrated from host services has its own saved rollback procedure for reactivating those services.

## From source

- Install Cargo, Rust 1.94+ and OpenSSH. Run `./vpn` from the repository root. For VPS installation, pass the server image with `./vpn access --image /path/to/VPN-Node-linux-x64.tar.gz`. Put the matching `.sha256` file from the build next to it.
- Run `cargo test --locked --workspace` to test the Rust workspace. On x86‑64 Linux, build the server image with `python3 containers/build_image.py --output VPN-Node-linux-x64.tar.gz`. This requires Python 3.12+, Docker, the `x86_64-unknown-linux-musl` Rust target, musl-tools and curl.
- CI connects to two disposable VPSs over SSH and tests both protocols, IPv4 and IPv6 exits, profile issuance and revocation, and rollback. [Lab commands](../.github/workflows/rust-containers.yml)
