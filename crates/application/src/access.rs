use crate::{rpc, Stack};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use vpn_domain::{
    deployment::{Access, Deployment, Device, Request},
    keys::KeyPair,
    profile::{self, AwgProfile},
    DeviceName, Group, Language,
};
use vpn_platform::{
    sharing,
    ssh::{Interrupt, Prompt, Ssh, TerminalPrompt},
    store::{self},
};

#[derive(Serialize, Deserialize)]
struct LocalKey {
    keys: KeyPair,
    confirmed: bool,
}
pub enum ShareEvent<'a> {
    Started(&'a DeviceName),
    Ready(&'a Path),
}
pub struct GuestProfile {
    pub name: DeviceName,
    intent: GuestIntent,
}
pub struct DeviceSession {
    pair: String,
    group: Group,
    ssh: Ssh,
}
impl DeviceSession {
    pub fn devices(&mut self) -> Result<Vec<Device>> {
        #[derive(Deserialize)]
        struct List {
            devices: Vec<Device>,
        }
        Ok(rpc::<List>(
            &mut self.ssh,
            "rpc",
            &Request::Devices {
                pair: self.pair.clone(),
            },
        )?
        .devices)
    }
    pub fn interrupt(&self) -> Interrupt {
        self.ssh.interrupt()
    }
}
enum GuestIntent {
    Share,
    Create { attempted_key: Option<String> },
    Copy(String),
}
impl GuestProfile {
    pub fn share(name: DeviceName) -> Self {
        Self {
            name,
            intent: GuestIntent::Share,
        }
    }
    pub fn new_device(name: DeviceName) -> Self {
        Self {
            name,
            intent: GuestIntent::Create {
                attempted_key: None,
            },
        }
    }
    pub fn copy(name: DeviceName, public: String) -> Self {
        Self {
            name,
            intent: GuestIntent::Copy(public),
        }
    }
    pub fn public(&self) -> Option<&str> {
        match &self.intent {
            GuestIntent::Copy(key) => Some(key),
            _ => None,
        }
    }
}
impl Stack {
    pub fn area(&self, group: Group) -> PathBuf {
        self.root().join(if group == Group::Direct {
            "direct"
        } else {
            "original"
        })
    }
    pub(crate) fn saved_public_key(&self, group: Group, id: &str) -> Option<String> {
        let path = self.area(group).join("keys").join(format!("{id}.json"));
        store::load::<LocalKey>(&path)
            .ok()
            .flatten()
            .map(|key| key.keys.public)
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
        intent: &mut GuestIntent,
    ) -> Result<(LocalKey, Access)> {
        let path = self.keyfile(g, name);
        let stored = store::load::<LocalKey>(&path)?;
        if let GuestIntent::Copy(expected) = intent {
            ensure!(
                stored.as_ref().is_some_and(|k| &k.keys.public == expected),
                "{}",
                self.store.language().pick(
                    "Restore the backup containing this device key.",
                    "Восстановите копию с ключом этого устройства."
                )
            );
        }
        let mut local = match stored {
            Some(k) => k,
            None => {
                ensure!(
                    !matches!(
                        intent,
                        GuestIntent::Create {
                            attempted_key: Some(_)
                        }
                    ),
                    "{name} · {}",
                    self.store.language().pick(
                        "The key changed. Refresh Devices.",
                        "Ключ изменился. Обновите список устройств."
                    )
                );
                let k = LocalKey {
                    keys: KeyPair::generate()?,
                    confirmed: false,
                };
                store::write_json(&path, &k)?;
                k
            }
        };
        let first_attempt = if let GuestIntent::Create { attempted_key } = intent {
            let first = attempted_key.is_none();
            ensure!(
                attempted_key
                    .as_ref()
                    .map_or(!local.confirmed, |k| k == &local.keys.public),
                "{name} · {}", self.store.language().pick(
                    "This name has a saved key. Choose another name or open the existing profile in Devices.",
                    "Для этого имени уже есть ключ. Введите другое имя или откройте прежний профиль в «Устройствах»."
                )
            );
            *attempted_key = Some(local.keys.public.clone());
            first
        } else {
            false
        };
        let grant: Access = rpc(
            s,
            "rpc",
            &Request::Issue {
                pair: p.pair.clone(),
                name: name.to_string(),
                public: local.keys.public.clone(),
                existing: local.confirmed || matches!(intent, GuestIntent::Copy(_)),
            },
        )?;
        if !local.confirmed {
            local.confirmed = true;
            store::write_json(&path, &local)?;
        }
        if first_attempt && grant.reopened {
            *intent = GuestIntent::Create {
                attempted_key: None,
            };
            anyhow::bail!(
                "{name} · {}",
                self.store.language().pick(
                    "This device already exists. Refresh Devices.",
                    "Устройство уже существует. Обновите список устройств."
                )
            );
        }
        Ok((local, grant))
    }
    pub(crate) fn owner(&self, p: &Deployment, g: Group, s: &mut Ssh) -> Result<Vec<PathBuf>> {
        let (key, grant) = self.issue(
            p,
            g,
            &DeviceName::parse("Owner")?,
            s,
            &mut GuestIntent::Share,
        )?;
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
        let mut paths = Vec::new();
        self.share_to(g, names, None, |event| {
            if let ShareEvent::Ready(path) = event {
                paths.push(path.to_owned());
            }
        })?;
        Ok(paths)
    }
    pub fn share_to(
        &self,
        g: Group,
        names: &[DeviceName],
        output: Option<&Path>,
        progress: impl FnMut(ShareEvent<'_>),
    ) -> Result<()> {
        let mut profiles: Vec<_> = names.iter().cloned().map(GuestProfile::share).collect();
        self.save_with_session(g, &mut profiles, output, &mut None, progress)
    }
    pub fn save_with_session(
        &self,
        g: Group,
        profiles: &mut [GuestProfile],
        output: Option<&Path>,
        session: &mut Option<DeviceSession>,
        progress: impl FnMut(ShareEvent<'_>),
    ) -> Result<()> {
        self.save_with_prompt(g, profiles, output, session, &TerminalPrompt, progress)
    }
    pub fn save_with_prompt(
        &self,
        g: Group,
        profiles: &mut [GuestProfile],
        output: Option<&Path>,
        session: &mut Option<DeviceSession>,
        prompt: &dyn Prompt,
        mut progress: impl FnMut(ShareEvent<'_>),
    ) -> Result<()> {
        ensure!(
            profiles.iter().all(|p| p.name.folded() != "owner"),
            "Owner is reserved. Enter a device name."
        );
        let _lock = self.store.lock()?;
        let p = self.deployment()?;
        if let Some(dir) = output {
            sharing::prepare_export_folder(dir)?;
        }
        if let Some(session) = session {
            ensure!(
                session.pair == p.pair && session.group == g,
                "Device session changed"
            );
        }
        for guest in profiles {
            let name = &guest.name;
            progress(ShareEvent::Started(name));
            let cached = self.guest_file(g, name);
            let path = if let Some(public) = guest.public().filter(|_| cached.is_file()) {
                self.local_profile(g, name, Some(public))?
            } else {
                if session.is_none() {
                    *session = Some(self.device_session_with_prompt(g, prompt)?);
                }
                let (key, grant) = self
                    .issue(
                        &p,
                        g,
                        name,
                        &mut session.as_mut().unwrap().ssh,
                        &mut guest.intent,
                    )
                    .with_context(|| {
                        format!(
                            "{} {name}",
                            self.store.language().pick("Device", "Устройство")
                        )
                    })?;
                let (ip, _, udp) = p.entry(g, false);
                let path = cached;
                write_profile(&path, &key, &grant, &grant.address, &format!("{ip}:{udp}"))?;
                store::write_json(&path.with_file_name("name.json"), &grant.name)?;
                // A retry of a failed export copies this exact profile, even after changing the folder.
                guest.intent = GuestIntent::Copy(key.keys.public);
                path
            };
            let exported = if let Some(folder) = output {
                let target = folder.join(format!("{}.conf", name.filename(true)));
                sharing::copy_profile(&path, &target)
                    .with_context(|| format!("Save the profile for {name}"))?;
                target
            } else {
                sharing::export(&path, name)?
            };
            progress(ShareEvent::Ready(&exported));
        }
        Ok(())
    }
    pub fn export_device(
        &self,
        g: Group,
        name: &DeviceName,
        public: Option<&str>,
        target: &Path,
    ) -> Result<()> {
        let _lock = self.store.lock()?;
        sharing::copy_profile(&self.local_profile(g, name, public)?, target)
    }
    pub fn export_owner(&self, g: Group, folder: &Path) -> Result<Vec<PathBuf>> {
        let _lock = self.store.lock()?;
        let group = if g == Group::Direct {
            "direct"
        } else {
            "original"
        };
        let target = folder.join(group);
        let profiles = self.area(g).join("profiles");
        let mut files = Vec::new();
        for role in if g == Group::Direct {
            &["A"][..]
        } else {
            &["A", "B"][..]
        } {
            for format in ["AmneziaVPN.conf", "AWG31.conf", "Xray.txt"] {
                let filename = format!("{role}-{format}");
                let path = target.join(&filename);
                sharing::copy_profile(&profiles.join(filename), &path)?;
                files.push(path);
            }
        }
        Ok(files)
    }
    pub fn guest_file(&self, g: Group, name: &DeviceName) -> PathBuf {
        self.area(g)
            .join("guests")
            .join(name.key_id())
            .join("VPN.conf")
    }
    pub fn device_session(&self, g: Group) -> Result<DeviceSession> {
        self.device_session_with_prompt(g, &TerminalPrompt)
    }
    pub fn device_session_with_prompt(
        &self,
        g: Group,
        prompt: &dyn Prompt,
    ) -> Result<DeviceSession> {
        Ok(DeviceSession {
            pair: self.deployment()?.pair,
            group: g,
            ssh: self.connect_with_prompt(g.gateway(), prompt)?,
        })
    }
    pub fn devices(&self, g: Group) -> Result<Vec<Device>> {
        self.devices_with_prompt(g, &TerminalPrompt)
    }
    pub fn devices_with_prompt(&self, g: Group, prompt: &dyn Prompt) -> Result<Vec<Device>> {
        self.device_session_with_prompt(g, prompt)?.devices()
    }
    pub fn revoke(&self, g: Group, name: &DeviceName, public: &str) -> Result<()> {
        self.revoke_with_prompt(g, name, public, &TerminalPrompt)
    }
    pub fn revoke_with_prompt(
        &self,
        g: Group,
        name: &DeviceName,
        public: &str,
        prompt: &dyn Prompt,
    ) -> Result<()> {
        ensure!(name.folded() != "owner", "The owner profile must be kept");
        let _lock = self.store.lock()?;
        // The expected public key prevents a stale selection removing a replacement device.
        self.query_with_prompt::<Value>(
            g,
            |pair| Request::Revoke {
                pair,
                name: name.to_string(),
                public: public.to_string(),
            },
            prompt,
        )?;
        let keyfile = self.keyfile(g, name);
        if store::load::<LocalKey>(&keyfile)?.is_some_and(|k| k.keys.public == public) {
            let file = self.guest_file(g, name);
            let folder = file.parent().context("Missing device folder")?;
            for cached in [
                file.clone(),
                folder.join("name.json"),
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
    pub fn guest_profile_path(
        &self,
        g: Group,
        name: &DeviceName,
        public: Option<&str>,
    ) -> Result<PathBuf> {
        let _lock = self.store.lock()?;
        self.local_profile(g, name, public)
    }
    pub fn guest_qr_bundle(
        &self,
        g: Group,
        name: &DeviceName,
        public: Option<&str>,
        l: Language,
    ) -> Result<sharing::QrBundle> {
        let _lock = self.store.lock()?;
        let source = self.local_profile(g, name, public)?;
        sharing::qr_bundle(&source, name, l)
    }
    pub fn guest_recipient_card(
        &self,
        g: Group,
        name: &DeviceName,
        public: Option<&str>,
        l: Language,
    ) -> Result<String> {
        let _lock = self.store.lock()?;
        let source = self.local_profile(g, name, public)?;
        sharing::recipient_card_html(&source, name, l)
    }
    pub fn owner_profile_files(&self, g: Group) -> Result<Vec<(String, PathBuf)>> {
        let _lock = self.store.lock()?;
        let profiles = self.area(g).join("profiles");
        let mut files = Vec::new();
        for role in if g == Group::Direct {
            &["A"][..]
        } else {
            &["A", "B"][..]
        } {
            for format in ["AmneziaVPN.conf", "AWG31.conf", "Xray.txt"] {
                let filename = format!("{role}-{format}");
                let path = profiles.join(&filename);
                if path.is_file() {
                    files.push((filename, path));
                }
            }
        }
        Ok(files)
    }
    pub fn qr(&self, g: Group, name: &DeviceName) -> Result<PathBuf> {
        self.qr_for(g, name, None)
    }
    pub fn qr_for(&self, g: Group, name: &DeviceName, public: Option<&str>) -> Result<PathBuf> {
        let _lock = self.store.lock()?;
        let source = self.local_profile(g, name, public)?;
        sharing::qr(&source, name, self.store.language())
    }
    pub(crate) fn local_profile(
        &self,
        g: Group,
        name: &DeviceName,
        public: Option<&str>,
    ) -> Result<PathBuf> {
        let source = self.guest_file(g, name);
        ensure!(
            source.is_file(),
            "{}",
            self.store.language().pick(
                "Restore the backup containing this device's profile.",
                "Восстановите копию с профилем этого устройства."
            )
        );
        if let Some(public) = public {
            let local: Option<LocalKey> = store::load(&self.keyfile(g, name))?;
            ensure!(
                local.is_some_and(|key| key.keys.public == public),
                "{}",
                self.store.language().pick(
                    "Restore the backup containing this device key.",
                    "Восстановите копию с ключом этого устройства."
                )
            );
        }
        Ok(source)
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
