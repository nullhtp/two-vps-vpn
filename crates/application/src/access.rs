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
    ssh::{Interrupt, Prompt, Ssh, TerminalPrompt, UnsupportedOperation},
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
        let dns = self.dns_setting()?;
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
                write_profile(&path, &key, &grant, address, &endpoint, &dns)?;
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
                self.save_guest_access(
                    &p,
                    g,
                    name,
                    &key,
                    &grant,
                    &mut session.as_mut().unwrap().ssh,
                )?;
                // A retry of a failed export copies this exact profile, even after changing the folder.
                guest.intent = GuestIntent::Copy(key.keys.public);
                cached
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
                let source = profiles.join(filename);
                self.apply_saved_dns(&source)?;
                sharing::copy_profile(&source, &path)?;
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
    fn save_guest_access(
        &self,
        p: &Deployment,
        g: Group,
        name: &DeviceName,
        key: &LocalKey,
        grant: &Access,
        ssh: &mut Ssh,
    ) -> Result<()> {
        let path = self.guest_file(g, name);
        let (ip, tcp, udp) = p.entry(g, false);
        let fallback = path.with_file_name("Xray.txt");
        if let Some(reality) = &grant.reality {
            let link = profile::reality_link(
                &format!("{ip}:{tcp}"),
                p.server_name(g.gateway()),
                &serde_json::to_value(reality)?,
                name.as_str(),
            )?;
            reload_xray(ssh)?;
            store::atomic(&fallback, link.as_bytes())?;
        } else {
            store::remove_file(&fallback)?;
        }
        store::write_json(&path.with_file_name("name.json"), &grant.name)?;
        write_profile(
            &path,
            key,
            grant,
            &grant.address,
            &format!("{ip}:{udp}"),
            &self.dns_setting()?,
        )
    }

    pub fn owner_xray_link(&self, g: Group) -> Result<Option<String>> {
        let _lock = self.store.lock()?;
        sharing::read_xray_link(&self.area(g).join("profiles/A-Xray.txt"))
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
        let mut session = self.device_session_with_prompt(g, prompt)?;
        self.revoke_in_session(g, name, public, &mut session)?;
        Ok(())
    }
    fn revoke_in_session(
        &self,
        g: Group,
        name: &DeviceName,
        public: &str,
        session: &mut DeviceSession,
    ) -> Result<bool> {
        let result: Value = rpc(
            &mut session.ssh,
            "rpc",
            &Request::Revoke {
                pair: session.pair.clone(),
                name: name.to_string(),
                public: public.to_string(),
            },
        )?;
        let keyfile = self.keyfile(g, name);
        let matches = store::load::<LocalKey>(&keyfile)?.is_some_and(|k| k.keys.public == public);
        if result["reload_xray"] == true
            || (matches
                && self
                    .guest_file(g, name)
                    .with_file_name("Xray.txt")
                    .is_file())
        {
            reload_xray(&mut session.ssh)?;
        }
        if matches {
            let file = self.guest_file(g, name);
            let folder = file.parent().context("Missing device folder")?;
            for cached in [
                file.clone(),
                folder.join("Xray.txt"),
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
        Ok(result["revoked"].as_bool().unwrap_or(true))
    }
    pub fn reissue_guest_with_prompt(
        &self,
        g: Group,
        name: &DeviceName,
        expected: &str,
        prompt: &dyn Prompt,
    ) -> Result<String> {
        let _lock = self.store.lock()?;
        ensure!(
            name.folded() != "owner" && !self.guest_file(g, name).exists(),
            "Only a gateway-only guest can be reissued"
        );
        ensure!(
            store::load::<LocalKey>(&self.keyfile(g, name))?
                .is_none_or(|k| k.keys.public == expected),
            "Device identity changed. Refresh devices."
        );
        let p = self.deployment()?;
        let mut session = self.device_session_with_prompt(g, prompt)?;
        ensure!(
            session.devices()?.iter().any(|d| !d.owner
                && d.public == expected
                && DeviceName::parse(&d.name).is_ok_and(|n| n.folded() == name.folded())),
            "Gateway identity changed. Refresh devices."
        );
        ensure!(
            self.revoke_in_session(g, name, expected, &mut session)?,
            "Gateway device was already removed"
        );
        let (key, grant) = self.issue(&p, g, name, &mut session.ssh, &mut GuestIntent::Share)?;
        self.save_guest_access(&p, g, name, &key, &grant, &mut session.ssh)?;
        Ok(key.keys.public)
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
                    self.apply_saved_dns(&path)?;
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
        self.apply_saved_dns(&source)?;
        Ok(source)
    }
    pub fn dns_setting(&self) -> Result<String> {
        let saved: Option<String> = store::load(&self.root().join("dns.json"))?;
        profile::client_dns(saved.as_deref().unwrap_or(profile::DEFAULT_DNS))
    }
    pub fn set_dns_setting(&self, value: &str) -> Result<String> {
        let dns = profile::client_dns(value)?;
        let _lock = self.store.lock()?;
        self.deployment()?;
        store::write_json(&self.root().join("dns.json"), &dns)?;
        Ok(dns)
    }
    pub(crate) fn apply_saved_dns(&self, path: &Path) -> Result<()> {
        if path.extension().is_some_and(|ext| ext == "conf")
            && self.root().join("dns.json").is_file()
        {
            let conf = std::fs::read_to_string(path)?;
            let updated = profile_with_dns(&conf, &self.dns_setting()?)?;
            if updated != conf {
                store::atomic(path, updated.as_bytes())?;
            }
        }
        Ok(())
    }
}
fn profile_with_dns(conf: &str, dns: &str) -> Result<String> {
    let mut out = String::new();
    let mut interface = false;
    let mut found = false;
    for line in conf.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            interface = trimmed == "[Interface]";
            if interface {
                found = true;
                out.push_str(line.trim_end_matches(['\r', '\n']));
                out.push_str(&format!("\nDNS = {dns}\n"));
                continue;
            }
        }
        let existing_dns = interface
            && trimmed
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "DNS");
        if !existing_dns {
            out.push_str(line);
        }
    }
    ensure!(found, "Missing Interface in saved profile");
    Ok(out)
}
fn reload_xray(ssh: &mut Ssh) -> Result<()> {
    match ssh.call("reload-xray", &[]) {
        Ok(_) => Ok(()),
        Err(e) if e.is::<UnsupportedOperation>() => Ok(()),
        Err(e) => Err(e).context("Reload Xray on the gateway"),
    }
}
fn write_profile(
    path: &Path,
    key: &LocalKey,
    grant: &Access,
    address: &str,
    endpoint: &str,
    dns: &str,
) -> Result<()> {
    let profile = AwgProfile {
        address,
        private: &key.keys.private,
        dns,
        server_public: &grant.public,
        psk: &grant.psk,
        endpoint,
        options: profile::defaults(&grant.header),
    };
    store::atomic(path, profile.render()?.as_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dns_changes_only_interface_and_is_repeatable() {
        let updated = profile_with_dns(
            "[Interface]\nPrivateKey = example\nDNS = old\n[Peer]\nEndpoint = example:443\n",
            "94.140.14.14",
        )
        .unwrap();
        assert_eq!(updated.matches("DNS = ").count(), 1);
        assert!(updated.contains("DNS = 94.140.14.14") && updated.contains("PrivateKey = example"));
        assert_eq!(profile_with_dns(&updated, "94.140.14.14").unwrap(), updated);
    }
}
