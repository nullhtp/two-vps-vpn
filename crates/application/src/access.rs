use crate::{rpc, Stack};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
use vpn_domain::{
    deployment::{Access, Deployment, Device, Request},
    keys::KeyPair,
    profile::{self, AwgProfile},
    DeviceName, Group,
};
use vpn_platform::{
    sharing,
    ssh::Ssh,
    store::{self},
};

#[derive(Serialize, Deserialize)]
struct LocalKey {
    keys: KeyPair,
    confirmed: bool,
}
impl Stack {
    pub fn area(&self, group: Group) -> PathBuf {
        self.root().join(if group == Group::Direct {
            "direct"
        } else {
            "original"
        })
    }
    fn keyfile(&self, g: Group, name: &DeviceName) -> PathBuf {
        self.area(g)
            .join("keys")
            .join(format!("{}.json", name.key_id()))
    }
    fn issue(
        &self,
        p: &Deployment,
        g: Group,
        name: &DeviceName,
        s: &mut Ssh,
    ) -> Result<(LocalKey, Access)> {
        let path = self.keyfile(g, name);
        let mut local = match store::load::<LocalKey>(&path)? {
            Some(k) => k,
            None => {
                let k = LocalKey {
                    keys: KeyPair::generate()?,
                    confirmed: false,
                };
                store::write_json(&path, &k)?;
                k
            }
        };
        let grant = rpc(
            s,
            "rpc",
            &Request::Issue {
                pair: p.pair.clone(),
                name: name.to_string(),
                public: local.keys.public.clone(),
                existing: local.confirmed,
            },
        )?;
        if !local.confirmed {
            local.confirmed = true;
            store::write_json(&path, &local)?;
        }
        Ok((local, grant))
    }
    pub(crate) fn owner(&self, p: &Deployment, g: Group, s: &mut Ssh) -> Result<Vec<PathBuf>> {
        let (key, grant) = self.issue(p, g, &DeviceName::parse("Owner")?, s)?;
        let reality = serde_json::to_value(
            grant
                .reality
                .as_ref()
                .context("Missing owner Xray credentials")?,
        )?;
        let folder = self.area(g).join("profiles");
        let mut paths = Vec::new();
        for backup in [false, true] {
            if backup && g == Group::Direct {
                continue;
            }
            let role = if backup { "B" } else { "A" };
            let (ip, tcp, udp) = p.entry(g, backup);
            let endpoint = format!("{ip}:{udp}");
            for (file, address) in [
                ("AmneziaVPN", grant.address.split(',').next().unwrap()),
                ("AWG31", &grant.address),
            ] {
                let path = folder.join(format!("{role}-{file}.conf"));
                write_profile(&path, &key, &grant, address, &endpoint)?;
                paths.push(path);
            }
            let path = folder.join(format!("{role}-Xray.txt"));
            store::atomic(
                &path,
                profile::reality_link(
                    &format!("{ip}:{tcp}"),
                    p.server_name(g.gateway()),
                    &reality,
                    role,
                )?
                .as_bytes(),
            )?;
            paths.push(path);
        }
        Ok(paths)
    }
    pub fn share(&self, g: Group, names: &[DeviceName]) -> Result<Vec<PathBuf>> {
        ensure!(
            names.iter().all(|n| n.folded() != "owner"),
            "Owner is reserved. Enter a device name."
        );
        let _lock = self.store.lock()?;
        let p = self.deployment()?;
        let mut s = self.connect(g.gateway())?;
        let mut paths = Vec::new();
        for name in names {
            let (key, grant) = self
                .issue(&p, g, name, &mut s)
                .with_context(|| format!("Device {name}; repeat the batch to resume"))?;
            let (ip, _, udp) = p.entry(g, false);
            let path = self.guest_file(g, name);
            write_profile(&path, &key, &grant, &grant.address, &format!("{ip}:{udp}"))?;
            paths.push(sharing::export(&path, name)?);
        }
        Ok(paths)
    }
    pub fn guest_file(&self, g: Group, name: &DeviceName) -> PathBuf {
        self.area(g)
            .join("guests")
            .join(name.key_id())
            .join("VPN.conf")
    }
    pub fn devices(&self, g: Group) -> Result<Vec<Device>> {
        #[derive(Deserialize)]
        struct List {
            devices: Vec<Device>,
        }
        Ok(self
            .query::<List>(g, |pair| Request::Devices { pair })?
            .devices)
    }
    pub fn revoke(&self, g: Group, name: &DeviceName, public: &str) -> Result<()> {
        ensure!(name.folded() != "owner", "The owner profile must be kept");
        let _lock = self.store.lock()?;
        // The expected public key prevents a stale selection removing a replacement device.
        self.query::<Value>(g, |pair| Request::Revoke {
            pair,
            name: name.to_string(),
            public: public.to_string(),
        })?;
        let keyfile = self.keyfile(g, name);
        if store::load::<LocalKey>(&keyfile)?.is_some_and(|k| k.keys.public == public) {
            let file = self.guest_file(g, name);
            let folder = file.parent().context("Missing device folder")?;
            for cached in [
                file.clone(),
                folder.join("Scan.html"),
                folder.join("Access.vpn"),
                folder
                    .join("sharing")
                    .join(format!("{}.conf", name.filename(true))),
            ] {
                store::remove_file(&cached)?;
            }
            store::remove_file(&keyfile)?;
        }
        Ok(())
    }
    pub fn qr(&self, g: Group, name: &DeviceName) -> Result<PathBuf> {
        let _lock = self.store.lock()?;
        let source = self.guest_file(g, name);
        ensure!(
            fs::metadata(&source).is_ok(),
            "First share this device on this computer"
        );
        sharing::qr(&source, name, self.store.language())
    }
}
fn write_profile(
    path: &Path,
    key: &LocalKey,
    grant: &Access,
    address: &str,
    endpoint: &str,
) -> Result<()> {
    let profile = AwgProfile {
        address,
        private: &key.keys.private,
        dns: "1.1.1.1, 8.8.8.8",
        server_public: &grant.public,
        psk: &grant.psk,
        endpoint,
        options: profile::defaults(&grant.header),
    };
    store::atomic(path, profile.render()?.as_bytes())
}
