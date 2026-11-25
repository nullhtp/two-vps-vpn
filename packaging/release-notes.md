VPN Access v1.3.0 adds an optional direct Russian exit on server A.

- Choose **Backup and maintenance → Routing profiles** to install the additional entry or switch profile groups.
- The VPN terminates on A. Russian IP destinations leave A directly. Other destinations use a separate encrypted AmneziaWG link to B over IPv6.
- Import the new owner or guest profile once. Previously issued profiles retain their original ports, keys and routing.
- Owner connections, guest sharing, device lists, batch issuance and website routing use the selected group. The original group remains available from the same menu.
- From the command line, use **vpn direct install**, **vpn direct check**, or **vpn direct rollback**. The existing updater can install this release on macOS, Windows and Linux.
