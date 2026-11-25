# Operating VPN Access

[Home](../README.en.md) · [Русский](operations.ru.md)

## Installation and ports

The native application requires OpenSSH and curl and includes its own Python runtime. Choose `arm64` for Apple silicon or `x64` for Intel and AMD. Each release includes `SHA256SUMS`. Builds ship without Apple Developer ID or Windows Authenticode signatures. [Opening a downloaded app on macOS](https://support.apple.com/guide/mac-help/mh40616/mac)

With existing SSH aliases, run `./vpn --a ru-vps --b exit-vps --non-interactive`. Unattended setup requires key authentication and root or `sudo -n`. The wizard also accepts passwords and hides them as you type. On first login, compare the SSH fingerprint with the hosting panel. The wizard can reach one server through the other if direct SSH is unavailable.

- Run `./vpn plan --a ru-vps --b exit-vps` to see addresses and ports before installation. The original group prefers TCP 443 and UDP 1234. The wizard picks available alternatives when needed.
- Keep SSH open. In the provider firewall, allow the displayed TCP/UDP ports on A over IPv4, on B over IPv6 from A, and the inter-server UDP port over IPv6 between the servers. The original group’s direct backup also needs B’s client ports open over IPv4. The direct-exit group adds its own ports.
- If A’s assigned IPv6 is missing from its interface, the wizard asks for the address, prefix length and gateway. You can also pass `--a-v6 ADDRESS/PREFIX --a-gateway GATEWAY`. The error screen can prepare a message for your hosting provider. Reopen setup to resume.

## Profiles and devices

Open the owner profile folder from the app. Use `A-AmneziaVPN.conf` in AmneziaVPN for IPv4 inside the tunnel. Use `A-AWG31.conf` in a native AmneziaWG 3.1 client for IPv4 and IPv6. `A-Xray.txt` contains a VLESS + REALITY/XHTTP link for a compatible client. To cover all apps, use VPN/TUN mode and review client exclusions. In the original group, files starting with `B-` provide backup access from a network that can reach B’s IPv4.

Select the group in **Backup and maintenance → Routing profiles**. Devices keep using the profiles already imported on them. Reusing a device name reopens its profile on the issuing computer. If a QR code has several parts, scan them all. **Check first connection** watches for a handshake for up to 90 seconds.

| Terminal action | Original group | Direct exit |
| --- | --- | --- |
| Issue a profile | `./vpn share "Anna Phone"` | `./vpn direct share "Anna Phone"` |
| List devices | `./vpn users` | `./vpn direct devices` |
| Revoke access | `./vpn revoke "Anna Phone"` | `./vpn direct revoke "Anna Phone"` |
| Check a site | `./vpn route myip.ru` | `./vpn direct route myip.ru` |
| Test the connection | `./vpn check` | `./vpn direct check` |

For bulk issuance, select the intended group in the menu. The CLI command `./vpn share-batch --prefix Team --count 10` issues original profiles. It also accepts `--start 11`, a UTF-8 file with one device name per line, or `-` for stdin. Retry unfinished devices from the results screen.

## Diagnostics and recovery

- **Fix connection** tests HTTPS and the expected exits. For the original group, use `./vpn diagnose`, `./vpn status`, `./vpn check --backup` and `./vpn check --ipv6`. Use `--profiles-dir` to select existing owner profiles. To test a mobile network, turn off Wi-Fi, connect the phone’s profile and try one Russian and one foreign destination.
- **Backup and maintenance → Move to another computer** creates an encrypted backup of profiles and keys (AES-256-GCM, scrypt). Store its password of at least 10 characters separately. Restore the backup on the new computer and configure your SSH aliases there.
- **Server alerts** records an IPv6 link or country database incident after three consecutive failed checks. An HTTPS webhook is optional. **Software updates** shows versions and checksums, asks before interrupting VPN service and tests the VPN after installation. **Update VPN Access** updates the desktop application. To restore its previous version, you can also run `./VPNAccess --rollback-app` (Windows: `.\VPNAccess.exe --rollback-app`).
- `./vpn direct rollback` removes the additional direct-exit group. `./vpn rollback` removes the original installation. To remove both, remove the direct-exit group first. A fresh original installation keeps its configuration in `/opt/two-vps-vpn`, its initial settings in `before`, and its rollback archive in `/var/backups/`.

## Sources and releases

Component versions are pinned in `versions.json`. IP country identification uses the monthly DB-IP Country Lite database under CC BY 4.0. [DB-IP](https://db-ip.com/db/download/ip-to-country-lite) · [License](https://creativecommons.org/licenses/by/4.0/) · [Xray](https://github.com/XTLS/Xray-core) · [AmneziaWG](https://github.com/amnezia-vpn/amneziawg-go) · [AmneziaWG tools](https://github.com/amnezia-vpn/amneziawg-tools) · [NGINX stream](https://nginx.org/en/docs/stream/ngx_stream_proxy_module.html)

A tag matching the application version builds six archives. If publication fails, open **Actions → Native release → Re-run failed jobs**. To recover an older run whose archives are still available, choose **Run workflow** on `main` and enter the original run number in `source_run_id`.
