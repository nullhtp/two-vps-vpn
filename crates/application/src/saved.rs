use crate::Stack;
use anyhow::{ensure, Result};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use vpn_domain::{deployment::Device, hosts::hex_id, DeviceName, Group, Language};
use vpn_platform::{sharing, store};

/// Offline profiles may only have a hashed directory in an older backup.
#[derive(Clone)]
pub struct DeviceProfile {
    pub name: DeviceName,
    id: String,
    public: Option<String>,
    cached_key: Option<String>,
}
impl DeviceProfile {
    pub fn online(name: DeviceName, public: String) -> Self {
        Self {
            id: name.key_id(),
            name,
            public: Some(public),
            cached_key: None,
        }
    }
    pub fn storage_id(&self) -> &str {
        &self.id
    }
    pub fn cached_key(&self) -> Option<&str> {
        self.cached_key.as_deref()
    }
    pub fn public(&self) -> Option<&str> {
        self.public.as_deref()
    }
    fn file(&self, stack: &Stack, g: Group) -> Result<PathBuf> {
        if self.public.is_some() {
            return stack.local_profile(g, &self.name, self.public());
        }
        if let Some(expected) = &self.cached_key {
            ensure!(
                stack.saved_public_key(g, &self.id).as_ref() == Some(expected),
                "{}",
                stack.store.language().pick(
                    "Device key changed. Refresh Devices.",
                    "Ключ изменился. Обновите устройства."
                )
            );
        }
        let path = stack.area(g).join("guests").join(&self.id).join("VPN.conf");
        ensure!(path.is_file(), "The saved profile is no longer available");
        Ok(path)
    }
    pub fn export(&self, stack: &Stack, g: Group, target: &Path) -> Result<()> {
        let _lock = stack.store.lock()?;
        sharing::copy_profile(&self.file(stack, g)?, target)
    }
    pub fn qr(&self, stack: &Stack, g: Group, l: Language) -> Result<PathBuf> {
        let _lock = stack.store.lock()?;
        sharing::qr(&self.file(stack, g)?, &self.name, l)
    }
    pub fn stored_path(&self, stack: &Stack, g: Group) -> Result<PathBuf> {
        let _lock = stack.store.lock()?;
        self.file(stack, g)
    }
    pub fn qr_bundle(&self, stack: &Stack, g: Group, l: Language) -> Result<sharing::QrBundle> {
        let _lock = stack.store.lock()?;
        sharing::qr_bundle(&self.file(stack, g)?, &self.name, l)
    }
    pub fn recipient_card(&self, stack: &Stack, g: Group, l: Language) -> Result<String> {
        let _lock = stack.store.lock()?;
        sharing::recipient_card_html(&self.file(stack, g)?, &self.name, l)
    }
}

fn legacy_name(dir: &Path, id: &str) -> Option<DeviceName> {
    for entry in fs::read_dir(dir.join("sharing")).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("conf") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Ok(name) = DeviceName::parse(stem.trim_start_matches('_')) {
            if name.key_id() == id {
                return Some(name);
            }
        }
    }
    None
}
impl Stack {
    pub fn saved_devices(&self, g: Group, l: Language) -> Result<Vec<DeviceProfile>> {
        let _lock = self.store.lock()?;
        let entries = match fs::read_dir(self.area(g).join("guests")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut profiles = Vec::new();
        for entry in entries {
            let entry = entry?;
            let id = entry.file_name().to_string_lossy().into_owned();
            let dir = entry.path();
            if !hex_id(&id, 64) || !entry.file_type()?.is_dir() || !dir.join("VPN.conf").is_file() {
                continue;
            }
            let known_name = store::load::<String>(&dir.join("name.json"))
                .ok()
                .flatten()
                .and_then(|s| DeviceName::parse(&s).ok())
                .filter(|n| n.key_id() == id)
                .or_else(|| legacy_name(&dir, &id));
            let name = match known_name {
                Some(name) => name,
                None => {
                    DeviceName::parse(&format!("{} {}", l.pick("Profile", "Профиль"), &id[..12]))?
                }
            };
            profiles.push(DeviceProfile {
                name,
                cached_key: self.saved_public_key(g, &id),
                id,
                public: None,
            });
        }
        profiles.sort_by_cached_key(|p| p.name.folded());
        Ok(profiles)
    }
    pub fn remember_device_names(&self, g: Group, devices: &[Device]) -> Result<()> {
        let _lock = self.store.lock()?;
        for d in devices.iter().filter(|d| !d.owner) {
            let name = DeviceName::parse(&d.name)?;
            if let Ok(path) = self.local_profile(g, &name, Some(&d.public)) {
                let label = path.with_file_name("name.json");
                if store::load::<String>(&label).ok().flatten().as_deref() != Some(&d.name) {
                    store::write_json(&label, &d.name)?;
                }
            }
        }
        Ok(())
    }
}
