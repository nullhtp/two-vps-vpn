//! Container entry point. Management RPC is reachable only over docker exec stdin.
mod country;
mod disk;
mod identity;
mod network;
mod peers;
mod process;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use disk::Disk;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    env,
    io::{self, Read},
    net::ToSocketAddrs,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use vpn_domain::{
    deployment::{NodeConfig, Request, SiteRoute},
    routing::destination,
    Role,
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn health() -> Result<()> {
    ensure!(Path::new("/run/vpn/ready").is_file(), "Gateway is starting");
    process::run("ip", &["link", "show", "va-link"])?;
    process::run("ip", &["link", "show", "va-users"])?;
    process::run("nft", &["list", "table", "inet", "vpn_access"])?;
    Ok(())
}
fn last_handshake() -> u64 {
    process::output("awg", &["show", "va-link", "latest-handshakes"], None)
        .ok()
        .and_then(|s| s.split_whitespace().last()?.parse().ok())
        .unwrap_or(0)
}
#[derive(Default, Serialize, Deserialize)]
struct Alerts {
    enabled: bool,
    webhook: Option<String>,
    #[serde(default)]
    failures: u32,
    #[serde(default)]
    incident: bool,
    #[serde(default)]
    pending: Option<Value>,
}
fn maintain(d: &Disk, c: &NodeConfig) -> Result<()> {
    let _lock = d.lock()?;
    let mut alerts = d.maybe::<Alerts>("alerts.json")?.unwrap_or_default();
    if !alerts.enabled {
        return Ok(());
    }
    let stamp = last_handshake();
    let healthy = stamp != 0 && now().saturating_sub(stamp) < 210 && health().is_ok();
    alerts.failures = if healthy {
        0
    } else {
        alerts.failures.saturating_add(1)
    };
    if (alerts.failures >= 3 && !alerts.incident) || (healthy && alerts.incident) {
        alerts.incident = !healthy;
        let event = json!({"event":if healthy{"recovery"}else{"failure"},"server":c.role,"pair":c.deployment.pair,"check":"transit","at":now()});
        eprintln!("{event}");
        alerts.pending = Some(event);
    }
    if let Some(event) = &alerts.pending {
        if let Some(url) = alerts.webhook.as_deref() {
            let ok = process::output(
                "curl",
                &[
                    "--proto",
                    "=https",
                    "-fsS",
                    "--max-time",
                    "6",
                    "-H",
                    "Content-Type: application/json",
                    "-H",
                    &format!("Idempotency-Key: {}", vpn_domain::digest(event.to_string())),
                    "--data-binary",
                    "@-",
                    "--",
                    url,
                ],
                Some(&serde_json::to_vec(event)?),
            )
            .is_ok();
            if ok {
                alerts.pending = None
            }
        } else {
            alerts.pending = None
        }
    }
    d.put("alerts.json", &alerts)
}
fn dispatch(d: &Disk, req: Request) -> Result<Value> {
    let _lock = d.lock()?;
    if let Request::Initialize { config } = req {
        return Ok(serde_json::to_value(identity::initialize(d, config)?)?);
    }
    let cfg: NodeConfig = d.read("config.json")?;
    let pair = match &req {
        Request::Link { pair, .. }
        | Request::Issue { pair, .. }
        | Request::Revoke { pair, .. }
        | Request::Devices { pair }
        | Request::Route { pair, .. }
        | Request::Status { pair }
        | Request::Alerts { pair, .. } => pair,
        Request::Initialize { .. } => unreachable!(),
    };
    ensure!(cfg.deployment.pair == *pair, "Server pair changed");
    match req {
        Request::Link { peer, .. } => {
            identity::link(d, peer)?;
            Ok(json!({}))
        }
        Request::Issue {
            name,
            public,
            existing,
            ..
        } => Ok(serde_json::to_value(peers::issue(
            d, &cfg, &name, &public, existing,
        )?)?),
        Request::Revoke { name, public, .. } => {
            let (revoked, reload_xray) = peers::revoke(d, &cfg, &name, &public)?;
            Ok(json!({"revoked": revoked, "reload_xray": reload_xray}))
        }
        Request::Devices { .. } => Ok(json!({"devices":peers::devices(d)?})),
        Request::Route {
            destination: raw, ..
        } => {
            let name = destination(&raw)?;
            let geo: country::Countries = d.read("countries.json")?;
            let mut ips = BTreeSet::new();
            for addr in (name.as_str(), 443).to_socket_addrs()? {
                ips.insert(addr.ip());
            }
            ensure!(!ips.is_empty(), "Name lookup failed");
            let mut rows = Vec::new();
            for ip in ips {
                let special = match ip {
                    std::net::IpAddr::V4(v) => {
                        v.is_private()
                            || v.is_loopback()
                            || v.is_multicast()
                            || v.is_link_local()
                            || v.is_unspecified()
                            || v.is_broadcast()
                            || v.octets()[0] == 0
                            || v.octets()[0] >= 240
                            || v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])
                            || v.octets()[0] == 198 && (18..=19).contains(&v.octets()[1])
                    }
                    std::net::IpAddr::V6(v) => v.segments()[0] & 0xe000 != 0x2000,
                };
                let role = if geo.russian(ip) { Role::A } else { Role::B };
                let exit = if special {
                    None
                } else {
                    let target = ip.to_string();
                    let mut query = vec!["-j", if ip.is_ipv4() { "-4" } else { "-6" }];
                    query.extend(["route", "get"]);
                    query.push(&target);
                    if cfg.role != role {
                        query.extend(["mark", "0x6d12"]);
                    }
                    let response = process::output("ip", &query, None)
                        .ok()
                        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
                    (response.as_ref().and_then(|v| v[0]["dev"].as_str())
                        == Some(if cfg.role == role { "eth0" } else { "va-link" }))
                    .then_some(role)
                };
                rows.push(SiteRoute { ip, exit });
            }
            Ok(json!({"month":geo.month,"addresses":rows}))
        }
        Request::Status { .. } => Ok(
            json!({"role":cfg.role,"version":env!("CARGO_PKG_VERSION"),"healthy":health().is_ok(),"last_handshake":last_handshake(),"time":now()}),
        ),
        Request::Alerts {
            enabled, webhook, ..
        } => {
            let mut alerts = d.maybe::<Alerts>("alerts.json")?.unwrap_or_default();
            if let Some(on) = enabled {
                if let Some(s) = &webhook {
                    ensure!(
                        s.starts_with("https://") && !s.chars().any(char::is_control),
                        "Use an HTTPS webhook"
                    );
                }
                alerts.enabled = on;
                alerts.webhook = webhook;
                d.put("alerts.json", &alerts)?;
            }
            Ok(
                json!({"enabled":alerts.enabled,"webhook":alerts.webhook.is_some(),"incident":alerts.incident,"failures":alerts.failures}),
            )
        }
        Request::Initialize { .. } => unreachable!(),
    }
}
fn serve(d: &Disk) -> Result<()> {
    let ready = d.run.join("ready");
    let _ = std::fs::remove_file(&ready);
    let cfg: NodeConfig = d.read("config.json")?;
    let mut workers = {
        let _lock = d.lock()?;
        let geo = country::ensure_data(d, false)?;
        let id = d.read("identity.json")?;
        network::start(d, &cfg, &id, &geo)?
    };
    disk::write(&ready, b"ready\n", 0o600)?;
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, stop.clone())?;
    }
    let mut next_alert = now() + 60;
    let mut next_country = now() + 86400;
    while !stop.load(Ordering::Relaxed) {
        workers.check()?;
        if now() >= next_alert {
            if let Err(e) = maintain(d, &cfg) {
                eprintln!("Health check: {e}");
            }
            next_alert = now() + 60;
        }
        if now() >= next_country {
            let _lock = d.lock()?;
            if let Err(e) = country::ensure_data(d, true) {
                eprintln!("Country update: {e}");
            }
            next_country = now() + 86400;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let _ = std::fs::remove_file(ready);
    Ok(())
}
fn main() -> Result<()> {
    let d = Disk::system();
    match env::args().nth(1).as_deref() {
        Some("rpc") => {
            let mut bytes = Vec::new();
            io::stdin().take(65537).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 65536, "Request is too large");
            let value = dispatch(
                &d,
                serde_json::from_slice(&bytes).context("Invalid request")?,
            )?;
            serde_json::to_writer(io::stdout(), &value)?;
        }
        Some("health") => health()?,
        Some("serve") | None => serve(&d)?,
        Some("--version") => println!("v{}", env!("CARGO_PKG_VERSION")),
        _ => bail!("Use serve, health, rpc or --version"),
    }
    Ok(())
}
