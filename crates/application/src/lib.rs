//! The desktop workflows coordinate typed, idempotent operations on the two VPS.
pub mod access;
pub mod plan;
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use vpn_domain::{
    compose,
    deployment::{Deployment, LinkOffer, NodeConfig, PeerLink, Request},
    Group, Hosts, Role,
};
use vpn_platform::{
    assets::Image,
    ssh::Ssh,
    store::{self, Store},
};

pub struct Stack {
    pub store: Store,
    pub hosts: Hosts,
    pub batch: bool,
}
pub struct Pair {
    pub a: Ssh,
    pub b: Ssh,
}
impl Pair {
    fn get(&mut self, r: Role) -> &mut Ssh {
        match r {
            Role::A => &mut self.a,
            Role::B => &mut self.b,
        }
    }
}
pub fn rpc<T: DeserializeOwned>(s: &mut Ssh, operation: &str, req: &Request) -> Result<T> {
    s.json(operation, &serde_json::to_vec(req)?)
}
impl Stack {
    pub fn root(&self) -> PathBuf {
        self.store
            .root()
            .join("containers")
            .join(self.hosts.fingerprint())
    }
    pub fn deployment(&self) -> Result<Deployment> {
        let p: Deployment = store::load(&self.root().join("deployment.json"))?
            .context("Run Setup for this container pair first")?;
        p.validate()?;
        Ok(p)
    }
    pub fn connect(&self, role: Role) -> Result<Ssh> {
        Ssh::connect(&self.hosts, role, self.batch)
    }
    pub fn pair(&self) -> Result<Pair> {
        Ok(Pair {
            a: self.connect(Role::A)?,
            b: self.connect(Role::B)?,
        })
    }
    pub fn plan(&self, sni: &str) -> Result<Deployment> {
        let mut pair = self.pair()?;
        plan::discover(&mut pair.a, &mut pair.b, sni)
    }
    pub fn group(&self) -> Result<Group> {
        Ok(store::load(&self.root().join("group.json"))?.unwrap_or(Group::Direct))
    }
    pub fn select(&self, group: Group) -> Result<()> {
        let _lock = self.store.lock()?;
        self.deployment()?;
        store::write_json(&self.root().join("group.json"), &group)
    }
    pub fn install(
        &self,
        sni: &str,
        image: Option<&Path>,
        checksum: Option<&str>,
        approved: &Deployment,
    ) -> Result<Vec<PathBuf>> {
        let image = Image::open(image, checksum)?;
        let _lock = self.store.lock()?;
        let mut pair = self.pair()?;
        let p = plan::discover(&mut pair.a, &mut pair.b, sni)?;
        ensure!(
            &p == approved,
            "Server addresses or ports changed. Review the new plan before installing."
        );
        let plan_data = serde_json::to_vec(&p)?;
        for role in [Role::B, Role::A] {
            let remote = pair.get(role);
            remote
                .call("install-docker", &[])
                .with_context(|| format!("Server {role} needs Docker Engine and Compose v2"))?;
            remote.call("stage", &plan_data)?;
            let id = remote.call("image-present", &[]).unwrap_or_default();
            if id.trim_ascii() != image.id.as_bytes() {
                remote.file("image-load", &image.path)?;
            }
            ensure!(
                remote.call("image-present", &[])?.trim_ascii() == image.id.as_bytes(),
                "Server {role} loaded a different image"
            );
            remote.call("relay", compose::relay_config(&p, role).as_bytes())?;
            remote.call(
                "manifest",
                &serde_json::to_vec_pretty(&compose::project(&p, role)?)?,
            )?;
        }
        let mut initialize = |role| {
            rpc::<LinkOffer>(
                pair.get(role),
                "init",
                &Request::Initialize {
                    config: NodeConfig {
                        role,
                        deployment: p.clone(),
                    },
                },
            )
        };
        let b = initialize(Role::B)?;
        let a = initialize(Role::A)?;
        let header = b.header.context("Missing tunnel parameters")?;
        let psk = b.psk.context("Missing tunnel PSK")?;
        for (role, public) in [(Role::A, b.public), (Role::B, a.public)] {
            rpc::<Value>(
                pair.get(role),
                "init",
                &Request::Link {
                    pair: p.pair.clone(),
                    peer: PeerLink {
                        public,
                        header: header.clone(),
                        psk: psk.clone(),
                    },
                },
            )?;
        }
        for role in [Role::B, Role::A] {
            pair.get(role).call("validate", &[])?;
        }
        // Save both identities on disk before bringing up services so a partial install can be inspected or retried.
        store::write_json(&self.root().join("deployment.json"), &p)?;
        self.store.save_hosts(&self.hosts)?;
        for role in [Role::B, Role::A] {
            pair.get(role)
                .call("up", &[])
                .with_context(|| format!("Start container services on {role}"))?;
        }
        let mut files = Vec::new();
        for group in [Group::Direct, Group::Original] {
            files.extend(self.owner(&p, group, pair.get(group.gateway()))?);
        }
        Ok(files)
    }
    pub fn both(&self, make: impl Fn(String) -> Request) -> Result<Vec<Value>> {
        let p = self.deployment()?;
        let mut pair = self.pair()?;
        [Role::A, Role::B]
            .into_iter()
            .map(|r| rpc(pair.get(r), "rpc", &make(p.pair.clone())))
            .collect()
    }
    pub fn check(&self) -> Result<Vec<Value>> {
        let rows = self.both(|pair| Request::Status { pair })?;
        for row in &rows {
            ensure!(
                row["healthy"] == true,
                "Gateway {} is unhealthy",
                row["role"]
            );
            let age = row["time"]
                .as_u64()
                .zip(row["last_handshake"].as_u64())
                .filter(|(_, t)| *t > 0)
                .map(|(n, t)| Duration::from_secs(n.saturating_sub(t)));
            ensure!(
                age.is_some_and(|a| a < Duration::from_secs(210)),
                "No recent IPv6 tunnel handshake on {}",
                row["role"]
            );
        }
        Ok(rows)
    }
    pub fn rollback(&self) -> Result<()> {
        let p = self.deployment()?;
        let mut pair = self.pair()?;
        for role in [Role::A, Role::B] {
            let stored: Option<Deployment> = pair.get(role).json("stored-plan", &[])?;
            ensure!(
                stored.as_ref() == Some(&p),
                "Server {role} deployment identity changed"
            );
        }
        for role in [Role::A, Role::B] {
            pair.get(role).call("down", &[])?;
        }
        Ok(())
    }
    pub fn query<T: DeserializeOwned>(
        &self,
        group: Group,
        make: impl FnOnce(String) -> Request,
    ) -> Result<T> {
        let p = self.deployment()?;
        rpc(&mut self.connect(group.gateway())?, "rpc", &make(p.pair))
    }
}
pub fn format_json(item: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(item)?)
}
