use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};
use vpn_domain::{
    deployment::{Deployment, PublicNode, FORMAT},
    hosts::pair_id,
    Role,
};
use vpn_platform::ssh::Ssh;

#[derive(Debug)]
pub struct Ports {
    tcp: BTreeSet<u16>,
    udp: BTreeSet<u16>,
}
impl Ports {
    pub fn parse(list: &str) -> Self {
        let mut tcp = BTreeSet::new();
        let mut udp = BTreeSet::new();
        for row in list.lines() {
            let fields: Vec<_> = row.split_whitespace().collect();
            if let [proto, _, _, _, address, ..] = fields.as_slice() {
                if matches!(*proto, "udp" | "tcp") {
                    if let Some(p) = address.rsplit(':').next().and_then(|s| s.parse().ok()) {
                        if *proto == "tcp" {
                            tcp.insert(p);
                        } else {
                            udp.insert(p);
                        }
                    }
                    continue;
                }
            }
            for map in row.split(',') {
                if let Some((source, dest)) = map.split_once("->") {
                    let Some(range) = source.rsplit(':').next() else {
                        continue;
                    };
                    let (first, last) = range.split_once('-').unwrap_or((range, range));
                    if let (Ok(first), Ok(last)) = (first.parse::<u16>(), last.parse::<u16>()) {
                        if dest.trim().ends_with("/udp") {
                            udp.extend(first..=last)
                        } else {
                            tcp.extend(first..=last)
                        }
                    }
                }
            }
        }
        Self { tcp, udp }
    }
    fn choose(used: &mut BTreeSet<u16>, preferred: &[u16]) -> Result<u16> {
        let n = preferred
            .iter()
            .copied()
            .chain(20000..60000)
            .find(|p| !used.contains(p))
            .context("No unused port available")?;
        used.insert(n);
        Ok(n)
    }
}
fn route(value: &Value) -> Result<IpAddr> {
    let row = value
        .as_array()
        .and_then(|x| x.first())
        .context("No usable route to the peer")?;
    row.get("prefsrc")
        .or_else(|| row.get("src"))
        .and_then(Value::as_str)
        .context("No source address on route")?
        .parse()
        .context("Invalid route address")
}
fn v6(s: &mut Ssh, target: Ipv6Addr) -> Result<Ipv6Addr> {
    let json = s.json("route6", format!("{target}\n").as_bytes())?;
    match route(&json)? {
        IpAddr::V6(v) if v.segments()[0] & 0xe000 == 0x2000 => Ok(v),
        _ => bail!("A public routed IPv6 address is required"),
    }
}
fn ipv4(s: &mut Ssh) -> Result<Ipv4Addr> {
    match route(&s.json("route4", &[])?)? {
        IpAddr::V4(v)
            if !(v.is_unspecified() || v.is_private() || v.is_link_local() || v.is_loopback()) =>
        {
            Ok(v)
        }
        _ => bail!("A host-bound public IPv4 address is required for Docker port publishing"),
    }
}
fn scan(s: &mut Ssh, role: Role) -> Result<(String, Ipv4Addr, Ports, Option<Deployment>)> {
    let arch = s.call("arch", &[])?;
    ensure!(
        arch.trim_ascii() == b"x86_64",
        "The current node image requires an x86-64 Linux VPS ({role})"
    );
    s.call("tun", &[])
        .with_context(|| format!("Enable /dev/net/tun in the hosting panel for server {role}"))?;
    let machine = String::from_utf8(s.call("machine", &[])?)?
        .trim()
        .to_owned();
    let ports = Ports::parse(&String::from_utf8(s.call("listeners", &[])?)?);
    Ok((machine, ipv4(s)?, ports, s.json("stored-plan", &[])?))
}
pub fn discover(a: &mut Ssh, b: &mut Ssh, sni: &str) -> Result<Deployment> {
    let (am, a4, mut ap, pa) = scan(a, Role::A)?;
    let (bm, b4, mut bp, pb) = scan(b, Role::B)?;
    let pair = pair_id(&am, &bm)?;
    let b6 = v6(b, "2606:4700:4700::1111".parse()?)
        .context("Server B needs a public IPv6 and default IPv6 route")?;
    let a6 = v6(a, b6).context("Server A needs a public IPv6 route to B")?;
    ensure!(
        v6(b, a6)? == b6,
        "B selects a different source address when connecting to A"
    );
    if let (Some(left), Some(right)) = (&pa, &pb) {
        ensure!(
            left == right,
            "The servers hold different deployment manifests"
        );
    }
    if let Some(p) = pa.or(pb) {
        p.validate()?;
        ensure!(
            p.pair == pair && p.a.v4 == a4 && p.a.v6 == a6 && p.b.v4 == b4 && p.b.v6 == b6,
            "Existing deployment belongs to different servers or endpoint addresses"
        );
        return Ok(p);
    }
    let mut occupied: BTreeSet<_> = ap.udp.union(&bp.udp).copied().collect();
    let transit = Ports::choose(&mut occupied, &[51873, 51874])?;
    ap.udp.insert(transit);
    bp.udp.insert(transit);
    let a = PublicNode {
        v4: a4,
        v6: a6,
        tcp: Ports::choose(&mut ap.tcp, &[443, 8443])?,
        udp: Ports::choose(&mut ap.udp, &[1234, 1235])?,
    };
    let b = PublicNode {
        v4: b4,
        v6: b6,
        tcp: Ports::choose(&mut bp.tcp, &[443, 8443])?,
        udp: Ports::choose(&mut bp.udp, &[1234, 1235])?,
    };
    let p = Deployment {
        format: FORMAT,
        pair,
        a,
        b,
        relay_tcp: Ports::choose(&mut ap.tcp, &[8443, 9443])?,
        relay_udp: Ports::choose(&mut ap.udp, &[1235, 1236])?,
        transit,
        sni: sni.to_string(),
        direct_sni: None,
        dedicated_bridge: false,
    };
    p.validate()?;
    Ok(p)
}
