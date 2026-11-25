use crate::{
    country::Countries,
    disk::Disk,
    identity::Identity,
    peers,
    process::{output, run},
};
use anyhow::{ensure, Context, Result};
use std::{
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use vpn_domain::{
    deployment::{NodeConfig, AWG_PORT, LINK_PORT, XRAY_PORT},
    Role,
};
pub const LINK: &str = "va-link";
pub const USERS: &str = "va-users";
pub struct Workers(Vec<Child>);
impl Drop for Workers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Workers {
    pub fn check(&mut self) -> Result<()> {
        for child in &mut self.0 {
            ensure!(child.try_wait()?.is_none(), "AmneziaWG exited");
        }
        Ok(())
    }
    fn interface(&mut self, name: &str) -> Result<()> {
        let child = Command::new("amneziawg-go")
            .args(["-f", name])
            .env("WG_PROCESS_FOREGROUND", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        self.0.push(child);
        for _ in 0..100 {
            self.check()?;
            if Path::new("/sys/class/net").join(name).is_dir()
                && output("awg", &["show", "interfaces"], None)
                    .is_ok_and(|v| v.split_whitespace().any(|x| x == name))
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(80));
        }
        anyhow::bail!("AmneziaWG interface {name} did not start")
    }
}
fn local_destinations(c: &NodeConfig) -> Result<String> {
    use std::{collections::BTreeSet, net::IpAddr};
    #[derive(serde::Deserialize)]
    struct Interface {
        addr_info: Vec<Address>,
    }
    #[derive(serde::Deserialize)]
    struct Address {
        local: IpAddr,
        broadcast: Option<IpAddr>,
    }
    let rows: Vec<Interface> =
        serde_json::from_str(&output("ip", &["-j", "address", "show"], None)?)?;
    let node = c.deployment.node(c.role);
    let mut ips = BTreeSet::from([IpAddr::V4(node.v4), IpAddr::V6(node.v6)]);
    for a in rows.into_iter().flat_map(|i| i.addr_info) {
        ips.insert(a.local);
        ips.extend(a.broadcast);
    }
    let mut rules = String::new();
    for (family, ipv4) in [("ip", true), ("ip6", false)] {
        let addresses = ips
            .iter()
            .filter(|ip| ip.is_ipv4() == ipv4)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        rules.push_str(&format!("  {family} daddr {{ {addresses} }} drop\n"));
    }
    Ok(rules)
}

fn firewall(c: &NodeConfig, geo: &Countries, local: &str) -> String {
    let peer = c.deployment.node(c.role.other()).v6;
    let (selection4, selection6, last) = if c.role == Role::A {
        ("return", "return", "meta mark set 0x6d12")
    } else {
        (
            "meta mark set 0x6d12 return",
            "meta mark set 0x6d12 return",
            "return",
        )
    };
    let b_ingress = if c.role == Role::B {
        format!("ip6 saddr != {peer} tcp dport {XRAY_PORT} drop\nip6 saddr != {peer} udp dport {AWG_PORT} drop")
    } else {
        String::new()
    };
    let remote = if c.role == Role::A { 2 } else { 1 };
    let target_port = vpn_domain::deployment::REALITY_TARGET_PORT;
    let mut nft = format!(
        r#"table inet vpn_access {{
 set ru4 {{ type ipv4_addr; flags interval; auto-merge; }}
 set ru6 {{ type ipv6_addr; flags interval; auto-merge; }}
 chain choose {{
{local}
  ip daddr {{ 0.0.0.0/8,10.0.0.0/8,100.64.0.0/10,127.0.0.0/8,169.254.0.0/16,172.16.0.0/12,192.168.0.0/16,198.18.0.0/15,224.0.0.0/4,240.0.0.0/4 }} drop
  ip6 daddr != 2000::/3 drop
  ip daddr @ru4 counter {selection4}
  ip6 daddr @ru6 counter {selection6}
  counter {last}
 }}
 chain ingress {{ type filter hook prerouting priority mangle; policy accept;
  iifname "va-users" jump choose
 }}
 chain local_out {{ type route hook output priority mangle; policy accept;
  meta skuid 65532 ip daddr 127.0.0.1 tcp dport {target_port} accept
  meta skuid 65532 ip daddr 127.0.0.11 udp dport 53 accept
  meta skuid 65532 ip daddr 127.0.0.11 tcp dport 53 accept
  meta skuid 65532 ct direction original jump choose
 }}
 chain input {{ type filter hook input priority filter; policy accept;
  udp dport {LINK_PORT} meta nfproto ipv4 drop
  ip6 saddr != {peer} udp dport {LINK_PORT} drop
  {b_ingress}
  iifname "va-users" drop
  iifname "va-link" ct state established,related accept
  iifname "va-link" drop
 }}
 chain forward {{ type filter hook forward priority filter; policy drop;
  ct state established,related accept
  iifname "va-users" oifname {{ "eth0", "va-link" }} accept
  iifname "va-link" oifname "eth0" ip saddr 10.237.91.{remote} accept
  iifname "va-link" oifname "eth0" ip6 saddr fd74:88ba:95a0:1::{remote} accept
 }}
 chain guard {{ type filter hook postrouting priority filter - 20; policy accept;
  meta mark 0x6d12 oifname != "va-link" drop
  oifname "va-link" tcp flags & syn == syn tcp option maxseg size > 1200 tcp option maxseg size set 1200
 }}
 chain nat {{ type nat hook postrouting priority srcnat; policy accept;
  iifname {{ "va-users","va-link" }} oifname "eth0" masquerade
  oifname "va-link" meta mark 0x6d12 masquerade
 }}
}}
"#
    );
    nft.push_str(&geo.rules());
    nft
}
pub fn start(d: &Disk, c: &NodeConfig, id: &Identity, geo: &Countries) -> Result<Workers> {
    let mut nft = firewall(c, geo, &local_destinations(c)?);
    if output("nft", &["list", "table", "inet", "vpn_access"], None).is_ok() {
        nft.insert_str(0, "delete table inet vpn_access\n");
    }
    output("nft", &["-c", "-f", "-"], Some(nft.as_bytes()))?;
    output("nft", &["-f", "-"], Some(nft.as_bytes()))?;
    for family in ["-4", "-6"] {
        run(
            "ip",
            &[
                family,
                "route",
                "replace",
                "unreachable",
                "default",
                "metric",
                "32760",
                "table",
                "19612",
            ],
        )?;
        if !output("ip", &[family, "rule", "show"], None)?
            .lines()
            .any(|s| s.starts_with("19612:") && s.contains("0x6d12") && s.contains("19612"))
        {
            run(
                "ip",
                &[
                    family, "rule", "add", "pref", "19612", "fwmark", "0x6d12", "lookup", "19612",
                ],
            )?;
        }
    }
    let mut workers = Workers(Vec::new());
    workers.interface(LINK)?;
    peers::link_config(d, c, id)?;
    run(
        "awg",
        &[
            "setconf",
            LINK,
            d.run.join("link.conf").to_str().context("Invalid path")?,
        ],
    )?;
    let n = if c.role == Role::A { 1 } else { 2 };
    run(
        "ip",
        &["addr", "replace", &format!("10.237.91.{n}/30"), "dev", LINK],
    )?;
    run(
        "ip",
        &[
            "-6",
            "addr",
            "replace",
            &format!("fd74:88ba:95a0:1::{n}/126"),
            "dev",
            LINK,
            "nodad",
        ],
    )?;
    run("ip", &["link", "set", LINK, "mtu", "1280", "up"])?;
    for fam in ["-4", "-6"] {
        run(
            "ip",
            &[
                fam, "route", "replace", "default", "dev", LINK, "metric", "50", "table", "19612",
            ],
        )?;
    }
    workers.interface(USERS)?;
    peers::recover(d, c, id)?;
    let (v4, v6) = peers::subnets(c.role);
    run(
        "ip",
        &["addr", "replace", &format!("{v4}.1/24"), "dev", USERS],
    )?;
    run(
        "ip",
        &[
            "-6",
            "addr",
            "replace",
            &format!("{v6}::1/64"),
            "dev",
            USERS,
            "nodad",
        ],
    )?;
    run("ip", &["link", "set", USERS, "mtu", "1280", "up"])?;
    Ok(workers)
}
