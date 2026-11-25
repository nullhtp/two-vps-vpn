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
fn sync(d: &Disk, role: Role, id: &Identity, peers: &Peers) -> Result<()> {
    let mut s = interface(&id.client.private, AWG_PORT, &id.header);
    for p in peers.values() {
        s.push_str(&format!(
            "\n[Peer]\nPublicKey = {}\nPresharedKey = {}\nAllowedIPs = {}\n",
            p.public,
            p.psk,
            address(role, p.slot, p.owner)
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
    sync(d, c.role, id, &load(d)?.active)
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
                psk: keys::psk()?,
            },
        );
        d.put("devices.json", &registry)?;
    }
    let id: Identity = d.read("identity.json")?;
    sync(d, c.role, &id, &registry.active)?;
    let p = &registry.active[&key];
    Ok(Access {
        name: p.name.clone(),
        address: address(c.role, p.slot, owner),
        public: id.client.public.clone(),
        header: id.header.clone(),
        psk: p.psk.clone(),
        reopened,
        reality: owner.then(|| id.reality()),
    })
}
pub fn revoke(d: &Disk, c: &NodeConfig, n: &str, public: &str) -> Result<bool> {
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
    let removed = registry.active.remove(&key).is_some();
    if removed {
        registry.revoked.insert(public.to_owned());
        d.put("devices.json", &registry)?;
    }
    sync(d, c.role, &d.read("identity.json")?, &registry.active)?;
    Ok(removed)
}
pub fn devices(d: &Disk) -> Result<Vec<Device>> {
    let mut stamps = BTreeMap::new();
    if Path::new("/sys/class/net/va-users").exists() {
        for line in
            process::output("awg", &["show", "va-users", "latest-handshakes"], None)?.lines()
        {
            if let Some((k, v)) = line.split_once(char::is_whitespace) {
                stamps.insert(k.to_owned(), v.trim().parse::<u64>()?);
            }
        }
    }
    Ok(load(d)?
        .active
        .into_values()
        .map(|p| Device {
            seen: *stamps.get(&p.public).unwrap_or(&0),
            name: p.name,
            public: p.public,
            owner: p.owner,
        })
        .collect())
}
