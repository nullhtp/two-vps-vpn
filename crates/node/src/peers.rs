use crate::{
    disk::{write, Disk},
    identity::Identity,
    process,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use vpn_domain::{
    deployment::{Access, Device, NodeConfig, PeerLink, AWG_PORT, LINK_PORT},
    keys,
    profile::AWG_DEFAULTS,
    DeviceName, Role,
};

#[derive(Clone, Serialize, Deserialize)]
struct Peer {
    name: String,
    public: String,
    psk: String,
    slot: u8,
    owner: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uuid: Option<String>,
}
type Peers = BTreeMap<String, Peer>;
#[derive(Default, Serialize, Deserialize)]
struct Registry {
    active: Peers,
    revoked: BTreeSet<String>,
}
fn load(d: &Disk) -> Result<Registry> {
    if let Some(saved) = d.maybe("devices.json")? {
        return Ok(saved);
    }
    let mut active: Peers = d.maybe("peers.json")?.unwrap_or_default();
    let revoked: BTreeSet<String> = d.maybe("revoked.json")?.unwrap_or_default();
    active.retain(|_, p| !revoked.contains(&p.public));
    Ok(Registry { active, revoked })
}
pub fn subnets(role: Role) -> (&'static str, &'static str) {
    match role {
        Role::A => ("10.203.71", "fd52:f31b:a41"),
        Role::B => ("10.91.73", "fd6c:9a87:735e"),
    }
}
fn address(role: Role, slot: u8, dual: bool) -> String {
    let (v4, v6) = subnets(role);
    if dual {
        format!("{v4}.{slot}/32, {v6}::{slot:x}/128")
    } else {
        format!("{v4}.{slot}/32")
    }
}
fn interface(private: &str, port: u16, header: &str) -> String {
    let mut s=format!("[Interface]\nPrivateKey = {private}\nListenPort = {port}\nHeaderProtectionKey = {header}\n");
    for (k, v) in AWG_DEFAULTS {
        s.push_str(&format!("{k} = {v}\n"));
    }
    s
}
pub fn link_config(d: &Disk, c: &NodeConfig, id: &Identity) -> Result<()> {
    let peer: PeerLink = d.read("link.json")?;
    let remote = c.deployment.node(c.role.other());
    let mut s = interface(&id.tunnel.private, LINK_PORT, &peer.header);
    s.push_str(&format!("\n[Peer]\nPublicKey = {}\nPresharedKey = {}\nAllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = [{}]:{}\nPersistentKeepalive = 20\n",peer.public,peer.psk,remote.v6,c.deployment.transit));
    write(&d.run.join("link.conf"), s.as_bytes(), 0o600)
}
fn sync(d: &Disk, c: &NodeConfig, id: &Identity, peers: &Peers) -> Result<()> {
    let guest_uuids: Vec<_> = peers
        .values()
        .filter(|p| !p.owner)
        .filter_map(|p| p.uuid.as_deref())
        .collect();
    write(
        &d.xray.join("config.json"),
        &serde_json::to_vec(&id.xray_config(c, &guest_uuids))?,
        0o640,
    )?;
    let mut s = interface(&id.client.private, AWG_PORT, &id.header);
    for p in peers.values() {
        s.push_str(&format!(
            "\n[Peer]\nPublicKey = {}\nPresharedKey = {}\nAllowedIPs = {}\n",
            p.public,
            p.psk,
            address(c.role, p.slot, p.owner)
        ));
    }
    let conf = d.run.join("clients.conf");
    write(&conf, s.as_bytes(), 0o600)?;
    if Path::new("/sys/class/net/va-users").exists() {
        process::run(
            "awg",
            &[
                "syncconf",
                "va-users",
                conf.to_str().context("Invalid configuration path")?,
            ],
        )?;
    }
    Ok(())
}
pub fn recover(d: &Disk, c: &NodeConfig, id: &Identity) -> Result<()> {
    sync(d, c, id, &load(d)?.active)
}
pub fn issue(d: &Disk, c: &NodeConfig, n: &str, public: &str, existing: bool) -> Result<Access> {
    ensure!(keys::valid_key(public), "Invalid AmneziaWG key");
    let name = DeviceName::parse(n)?;
    let key = name.folded();
    let owner = key == "owner";
    let mut registry = load(d)?;
    ensure!(
        !registry.revoked.contains(public),
        "This key was revoked. Create a fresh device key."
    );
    let reopened = registry.active.contains_key(&key);
    ensure!(
        !existing || reopened,
        "This device was revoked. Refresh Devices."
    );
    ensure!(
        !registry
            .active
            .iter()
            .any(|(k, p)| k != &key && p.public == public),
        "This key already belongs to another device."
    );
    if let Some(old) = registry.active.get(&key) {
        ensure!(
            old.public == public,
            "This name already belongs to a different device key."
        )
    } else {
        let slot = if owner {
            2
        } else {
            (3..=254)
                .find(|i| registry.active.values().all(|p| p.slot != *i))
                .context("This address pool is full.")?
        };
        registry.active.insert(
            key.clone(),
            Peer {
                name: name.to_string(),
                public: public.into(),
                slot,
                owner,
                uuid: None,
                psk: keys::psk()?,
            },
        );
    }
    let peer = registry
        .active
        .get_mut(&key)
        .expect("peer was inserted or reopened");
    let needs_uuid = !owner && peer.uuid.is_none();
    if needs_uuid {
        peer.uuid = Some(keys::uuid()?);
    }
    if !reopened || needs_uuid {
        d.put("devices.json", &registry)?;
    }
    let id: Identity = d.read("identity.json")?;
    sync(d, c, &id, &registry.active)?;
    let p = &registry.active[&key];
    Ok(Access {
        name: p.name.clone(),
        address: address(c.role, p.slot, owner),
        public: id.client.public.clone(),
        header: id.header.clone(),
        psk: p.psk.clone(),
        reopened,
        reality: Some(id.reality_for(if owner {
            &id.uuid
        } else {
            p.uuid.as_deref().context("Missing guest Xray credential")?
        })),
    })
}
pub fn revoke(d: &Disk, c: &NodeConfig, n: &str, public: &str) -> Result<(bool, bool)> {
    let name = DeviceName::parse(n)?;
    let mut registry = load(d)?;
    let key = name.folded();
    ensure!(key != "owner", "The owner profile must be kept.");
    if let Some(p) = registry.active.get(&key) {
        ensure!(
            p.public == public,
            "This profile changed. Refresh Devices before revoking access."
        );
    }
    let removed = registry.active.remove(&key);
    // Retry an interrupted reload even if the registry was already committed.
    let reload = removed
        .as_ref()
        .map_or_else(|| registry.revoked.contains(public), |p| p.uuid.is_some());
    if removed.is_some() {
        registry.revoked.insert(public.to_owned());
        d.put("devices.json", &registry)?;
    }
    sync(d, c, &d.read("identity.json")?, &registry.active)?;
    Ok((removed.is_some(), reload))
}
#[derive(Clone, Copy, Default)]
pub(super) struct PeerTraffic {
    pub seen: u64,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
}

pub(super) fn parse_dump(dump: &str) -> BTreeMap<String, PeerTraffic> {
    let mut peers = BTreeMap::new();
    for line in dump.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        if let [public, _, _, _, handshake, counts @ ..] = fields.as_slice() {
            if !public.is_empty() {
                peers.insert(
                    (*public).to_owned(),
                    PeerTraffic {
                        seen: handshake.parse().unwrap_or(0),
                        rx_bytes: counts.first().and_then(|n| n.parse().ok()),
                        tx_bytes: counts.get(1).and_then(|n| n.parse().ok()),
                    },
                );
            }
        }
    }
    peers
}

pub fn devices(d: &Disk) -> Result<Vec<Device>> {
    let traffic = if Path::new("/sys/class/net/va-users").exists() {
        parse_dump(&process::output(
            "awg",
            &["show", "va-users", "dump"],
            None,
        )?)
    } else {
        BTreeMap::new()
    };
    Ok(load(d)?
        .active
        .into_values()
        .map(|p| {
            let stats = traffic.get(&p.public).copied().unwrap_or_default();
            Device {
                seen: stats.seen,
                rx_bytes: stats.rx_bytes,
                tx_bytes: stats.tx_bytes,
                name: p.name,
                public: p.public,
                owner: p.owner,
            }
        })
        .collect())
}
