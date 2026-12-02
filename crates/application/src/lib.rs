//! The desktop workflows coordinate typed, idempotent operations on the two VPS.
pub mod access;
pub mod health;
pub mod plan;
pub mod saved;
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use vpn_domain::{
    compose,
    deployment::{Deployment, LinkOffer, PeerLink, Request},
    Group, Hosts, Role,
};
use vpn_platform::{
    assets::Image,
    ssh::{self, Prompt, Ssh, TerminalPrompt},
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
enum InstallMode<'a> {
    Setup {
        enroll_key: bool,
        reconnect: Option<&'a dyn Prompt>,
    },
    Update,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallEvent {
    Connecting(Role),
    Inspecting,
    VerifyingImage,
    Docker(Role),
    Upload { role: Role, sent: u64, total: u64 },
    LoadingImage(Role),
    Configuring(Role),
    Linking,
    Validating(Role),
    Starting(Role),
    Profiles,
    CheckingLink,
    LinkReady,
    LinkPending(String),
}
impl Pair {
    fn get(&mut self, r: Role) -> &mut Ssh {
        match r {
            Role::A => &mut self.a,
            Role::B => &mut self.b,
        }
    }
    fn verify_stored_plans(&mut self, approved: &Deployment, allow_unstaged: bool) -> Result<()> {
        for role in [Role::A, Role::B] {
            let stored: Option<Deployment> = self.get(role).json("stored-plan", &[])?;
            ensure!(
                stored.as_ref().map_or(allow_unstaged, |p| p == approved),
                "Server {role} deployment identity changed"
            );
        }
        Ok(())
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
            .join(self.hosts.storage_id())
    }
    pub fn deployment(&self) -> Result<Deployment> {
        let p: Deployment = store::load(&self.root().join("deployment.json"))?
            .context("Run Setup for this container pair first")?;
        p.validate()?;
        Ok(p)
    }
    pub fn connect(&self, role: Role) -> Result<Ssh> {
        self.connect_with_prompt(role, &TerminalPrompt)
    }
    pub fn connect_with_prompt(&self, role: Role, prompt: &dyn Prompt) -> Result<Ssh> {
        let identity = ssh::existing_app_key(&self.store);
        Ssh::connect_with_prompt(&self.hosts, role, self.batch, identity.as_deref(), prompt)
    }
    pub fn pair(&self) -> Result<Pair> {
        self.pair_with_prompt(&TerminalPrompt)
    }
    pub fn pair_with_prompt(&self, prompt: &dyn Prompt) -> Result<Pair> {
        Ok(Pair {
            a: self.connect_with_prompt(Role::A, prompt)?,
            b: self.connect_with_prompt(Role::B, prompt)?,
        })
    }
    pub fn plan(&self, sni: &str) -> Result<(Pair, Deployment)> {
        self.plan_with(sni, &mut |_| {})
    }
    pub fn plan_with(
        &self,
        sni: &str,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<(Pair, Deployment)> {
        self.plan_with_prompt(sni, report, &TerminalPrompt)
    }
    pub fn plan_with_prompt(
        &self,
        sni: &str,
        report: &mut dyn FnMut(InstallEvent),
        prompt: &dyn Prompt,
    ) -> Result<(Pair, Deployment)> {
        report(InstallEvent::Connecting(Role::A));
        let a = self.connect_with_prompt(Role::A, prompt)?;
        report(InstallEvent::Connecting(Role::B));
        let b = self.connect_with_prompt(Role::B, prompt)?;
        let mut pair = Pair { a, b };
        report(InstallEvent::Inspecting);
        let deployment = plan::discover(&mut pair.a, &mut pair.b, sni)?;
        Ok((pair, deployment))
    }
    pub fn group(&self) -> Result<Group> {
        Ok(store::load(&self.root().join("group.json"))?.unwrap_or(Group::Direct))
    }
    pub fn app_key_enrolled(&self) -> bool {
        ssh::existing_app_key(&self.store)
            .and_then(|path| std::fs::read(path.with_extension("pub")).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .is_some_and(|key| {
                store::load::<String>(&self.root().join("enrolled-key.json"))
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(&vpn_domain::digest(key.trim()))
            })
    }
    pub fn select(&self, group: Group) -> Result<()> {
        let _lock = self.store.lock()?;
        self.deployment()?;
        store::write_json(&self.root().join("group.json"), &group)
    }
    pub fn install(
        &self,
        pair: Pair,
        image: Option<&Path>,
        checksum: Option<&str>,
        approved: &Deployment,
    ) -> Result<Vec<PathBuf>> {
        self.install_with(pair, image, checksum, approved, &mut |_| {})
    }
    pub fn install_with(
        &self,
        pair: Pair,
        image: Option<&Path>,
        checksum: Option<&str>,
        approved: &Deployment,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<Vec<PathBuf>> {
        self.install_with_prompt(pair, image, checksum, approved, false, report)
    }
    pub fn install_with_prompt(
        &self,
        pair: Pair,
        image: Option<&Path>,
        checksum: Option<&str>,
        approved: &Deployment,
        enroll_key: bool,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<Vec<PathBuf>> {
        self.install_pair(
            pair,
            image,
            checksum,
            approved,
            InstallMode::Setup {
                enroll_key,
                reconnect: None,
            },
            report,
        )
    }

    pub fn install_reviewed(
        &self,
        preflight: (Pair, Deployment),
        image: Option<&Path>,
        checksum: Option<&str>,
        enroll_key: bool,
        prompt: &dyn Prompt,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<Vec<PathBuf>> {
        let (pair, approved) = preflight;
        self.install_pair(
            pair,
            image,
            checksum,
            &approved,
            InstallMode::Setup {
                enroll_key,
                reconnect: Some(prompt),
            },
            report,
        )
    }

    fn install_pair(
        &self,
        mut pair: Pair,
        image: Option<&Path>,
        checksum: Option<&str>,
        approved: &Deployment,
        mode: InstallMode<'_>,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<Vec<PathBuf>> {
        report(InstallEvent::VerifyingImage);
        let image = Image::open(image, checksum)?;
        let _lock = self.store.lock()?;
        report(InstallEvent::Inspecting);
        let p = match mode {
            InstallMode::Setup {
                reconnect: Some(prompt),
                ..
            } => {
                // A live preflight pair already checked routes, architecture and available ports.
                match pair.verify_stored_plans(approved, true) {
                    Ok(()) => approved.clone(),
                    Err(error) if error.is::<std::io::Error>() => {
                        pair = self.pair_with_prompt(prompt)?;
                        plan::discover(&mut pair.a, &mut pair.b, &approved.sni)?
                    }
                    Err(error) => return Err(error),
                }
            }
            _ => plan::discover(&mut pair.a, &mut pair.b, &approved.sni)?,
        };
        ensure!(
            &p == approved,
            "Server addresses or ports changed. Review the new plan before installing."
        );
        if let Some(previous) = store::load::<Deployment>(&self.root().join("deployment.json"))? {
            ensure!(
                previous.pair == p.pair,
                "These SSH addresses now point to a different server pair"
            );
        }
        let plan_data = serde_json::to_vec(&p)?;
        for role in [Role::B, Role::A] {
            let remote = pair.get(role);
            report(InstallEvent::Docker(role));
            remote
                .call("install-docker", &[])
                .with_context(|| format!("Server {role} needs Docker Engine and Compose v2"))?;
            remote.call("stage", &plan_data)?;
            let id = remote.call("image-present", &[]).unwrap_or_default();
            if !image.matches(&id) {
                remote
                    .file_with_progress("image-load", &image.path, |sent, total| {
                        report(InstallEvent::Upload { role, sent, total });
                        if sent == total {
                            report(InstallEvent::LoadingImage(role));
                        }
                    })
                    .with_context(|| format!("Transfer or load the image on server {role}"))?;
            }
            report(InstallEvent::Configuring(role));
            ensure!(
                image.matches(&remote.call("image-present", &[])?),
                "Server {role} loaded a different image"
            );
            remote.call("relay", compose::relay_config(&p, role).as_bytes())?;
            remote.call(
                "manifest",
                &serde_json::to_vec_pretty(&compose::project(&p, role)?)?,
            )?;
        }
        report(InstallEvent::Linking);
        let mut initialize = |role| {
            rpc::<LinkOffer>(
                pair.get(role),
                "init",
                &Request::Initialize {
                    config: p.node_config(role),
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
            report(InstallEvent::Validating(role));
            pair.get(role).call("validate", &[])?;
        }
        // Save both identities on disk before bringing up services so a partial install can be inspected or retried.
        store::write_json(&self.root().join("deployment.json"), &p)?;
        self.store.save_hosts(&self.hosts)?;
        if matches!(
            mode,
            InstallMode::Setup {
                enroll_key: true,
                ..
            }
        ) {
            if let Ok((_, pub_key)) = ssh::ensure_app_key(&self.store) {
                let payload = format!("{pub_key}\n");
                let mut enrolled = true;
                for role in [Role::B, Role::A] {
                    enrolled &= pair
                        .get(role)
                        .call("install-key", payload.as_bytes())
                        .is_ok();
                }
                let marker = self.root().join("enrolled-key.json");
                if enrolled {
                    store::write_json(&marker, &vpn_domain::digest(pub_key.trim()))?;
                } else {
                    store::remove_file(&marker)?;
                }
            }
        }
        for role in [Role::B, Role::A] {
            report(InstallEvent::Starting(role));
            pair.get(role)
                .call("up", &[])
                .with_context(|| format!("Start container services on {role}"))?;
        }
        let mut files = Vec::new();
        if matches!(mode, InstallMode::Setup { .. }) {
            report(InstallEvent::Profiles);
            for group in [Group::Direct, Group::Original] {
                files.extend(self.owner(&p, group, pair.get(group.gateway()))?);
            }
        }
        drop(_lock);
        report(InstallEvent::CheckingLink);
        match wait_for_link(&mut pair, &p.pair) {
            Ok(()) => report(InstallEvent::LinkReady),
            Err(e) => report(InstallEvent::LinkPending(format!("{e:#}"))),
        }
        Ok(files)
    }
    pub fn both(&self, make: impl Fn(String) -> Request) -> Result<Vec<Value>> {
        self.both_with_prompt(make, &TerminalPrompt)
    }
    pub fn both_with_prompt(
        &self,
        make: impl Fn(String) -> Request,
        prompt: &dyn Prompt,
    ) -> Result<Vec<Value>> {
        let p = self.deployment()?;
        let mut pair = self.pair_with_prompt(prompt)?;
        [Role::A, Role::B]
            .into_iter()
            .map(|r| rpc(pair.get(r), "rpc", &make(p.pair.clone())))
            .collect()
    }
    pub fn rollback(&self) -> Result<()> {
        self.rollback_with_prompt(&TerminalPrompt)
    }
    pub fn alerts_with_prompt(
        &self,
        enabled: Option<bool>,
        webhook: Option<String>,
        prompt: &dyn Prompt,
    ) -> Result<Vec<Value>> {
        if let Some(url) = &webhook {
            vpn_domain::routing::validate_webhook(url)?;
        }
        self.both_with_prompt(
            |pair| Request::Alerts {
                pair,
                enabled,
                webhook: webhook.clone(),
            },
            prompt,
        )
    }
    pub fn update_servers_with_prompt(
        &self,
        image: Option<&Path>,
        checksum: Option<&str>,
        prompt: &dyn Prompt,
        report: &mut dyn FnMut(InstallEvent),
    ) -> Result<()> {
        let approved = self.deployment()?;
        let mut pair = self.pair_with_prompt(prompt)?;
        pair.verify_stored_plans(&approved, false)?;
        self.install_pair(
            pair,
            image,
            checksum,
            &approved,
            InstallMode::Update,
            report,
        )?;
        Ok(())
    }
    pub fn rollback_with_prompt(&self, prompt: &dyn Prompt) -> Result<()> {
        let p = self.deployment()?;
        let mut pair = self.pair_with_prompt(prompt)?;
        pair.verify_stored_plans(&p, false)?;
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
        self.query_with_prompt(group, make, &TerminalPrompt)
    }
    pub fn query_with_prompt<T: DeserializeOwned>(
        &self,
        group: Group,
        make: impl FnOnce(String) -> Request,
        prompt: &dyn Prompt,
    ) -> Result<T> {
        let p = self.deployment()?;
        rpc(
            &mut self.connect_with_prompt(group.gateway(), prompt)?,
            "rpc",
            &make(p.pair),
        )
    }
}
fn check_status(row: &Value) -> Result<()> {
    ensure!(
        row["healthy"] == true,
        "Gateway {} is unhealthy",
        row["role"]
    );
    let age = row["time"]
        .as_u64()
        .zip(row["last_handshake"].as_u64())
        .filter(|(_, stamp)| *stamp > 0)
        .map(|(now, stamp)| now.saturating_sub(stamp));
    ensure!(
        age.is_some_and(|s| s < 210),
        "No recent IPv6 tunnel handshake on {}",
        row["role"]
    );
    Ok(())
}
fn wait_for_link(pair: &mut Pair, id: &str) -> Result<()> {
    let request = Request::Status {
        pair: id.to_owned(),
    };
    let since = Instant::now();
    loop {
        let a: Value = rpc(&mut pair.a, "rpc", &request)?;
        let b: Value = rpc(&mut pair.b, "rpc", &request)?;
        let status = check_status(&a).and_then(|()| check_status(&b));
        if status.is_ok() || since.elapsed() >= Duration::from_secs(20) {
            return status;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
pub fn format_json(item: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(item)?)
}
