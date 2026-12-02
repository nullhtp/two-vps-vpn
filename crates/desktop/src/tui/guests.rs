use super::{
    controller as ui, handshake,
    input::{export_path, Back},
    profiles,
};
use crate::{profile_error, Args};
use anyhow::{Context, Result};
use vpn_application::{
    access::{DeviceSession, GuestProfile},
    saved::DeviceProfile,
    Stack,
};
use vpn_domain::{deployment::Device, DeviceName, Group, Language};
use vpn_platform::{desktop, sharing};

pub(super) struct Row {
    local: Option<DeviceProfile>,
    remote: Option<Device>,
    owner: bool,
    stored: bool,
}
impl Row {
    pub fn name(&self, l: Language) -> &str {
        if self.owner {
            return l.pick("Owner", "Владелец");
        }
        if let Some(remote) = &self.remote {
            return &remote.name;
        }
        self.local.as_ref().unwrap().name.as_str()
    }
    fn id(&self) -> String {
        if self.owner {
            return "owner".into();
        }
        // A verified guest keeps its selection when the gateway profile is cached.
        // The name alone can be reused after revocation.
        if let Some(local) = &self.local {
            return format!(
                "guest/{}/{}",
                local.storage_id(),
                local.cached_key().unwrap_or_default()
            );
        }
        let remote = self.remote.as_ref().unwrap();
        match DeviceName::parse(&remote.name) {
            Ok(name) => format!("guest/{}/{}", name.key_id(), remote.public),
            Err(_) => format!("gateway/{}", remote.public),
        }
    }
    pub fn source(&self, l: Language) -> &'static str {
        if self.stored {
            l.pick("Saved copy", "Локальная копия")
        } else {
            l.pick("Gateway", "Шлюз")
        }
    }
    pub fn list_label(&self, l: Language, duplicate: bool) -> String {
        let mut label = self.name(l).to_owned();
        if duplicate {
            label.push_str(" · ");
            label.push_str(self.source(l));
        }
        if let Some(device) = &self.remote {
            label.push_str(" · ");
            label.push_str(&profiles::seen(device.seen, profiles::now(), l));
        }
        label
    }

    fn info(&self, l: Language) -> String {
        let copy = if self.stored {
            l.pick("Saved on this computer", "Сохранён на этом компьютере")
        } else {
            l.pick(
                "On the gateway · no local profile",
                "На шлюзе · локальной копии нет",
            )
        };
        let activity = self
            .remote
            .as_ref()
            .map(|d| profiles::seen(d.seen, profiles::now(), l))
            .unwrap_or_else(|| l.pick("Connection unchecked", "Связь не проверена").into());
        format!("{copy}\n{activity}")
    }
    fn expected(&self) -> Option<&str> {
        self.remote
            .as_ref()
            .map(|d| d.public.as_str())
            .or_else(|| self.local.as_ref()?.cached_key())
    }
    fn verified<'a>(&self, devices: &'a [Device], l: Language) -> Result<&'a Device> {
        devices
            .iter()
            .find(|d| {
                if self.owner || d.owner || Some(d.public.as_str()) != self.expected() {
                    return false;
                }
                let Ok(name) = DeviceName::parse(&d.name) else {
                    return false;
                };
                if let Some(local) = &self.local {
                    return name.key_id() == local.storage_id();
                }
                self.remote.as_ref().is_some_and(|r| r.name == d.name)
            })
            .context(l.pick(
                "Identity could not be verified. Refresh devices and check the gateway entry.",
                "Не удалось подтвердить ключ. Обновите устройства и проверьте запись со шлюза.",
            ))
    }
    fn profile(&self, stack: &Stack, g: Group, l: Language) -> Result<DeviceProfile> {
        if let Some(local) = &self.local {
            return Ok(local.clone());
        }
        let remote = self.remote.as_ref().context("Missing device")?;
        let name = DeviceName::parse(&remote.name)?;
        let mut copy = GuestProfile::copy(name.clone(), remote.public.clone());
        stack
            .save_with_session(g, std::slice::from_mut(&mut copy), None, &mut None, |_| {})
            .map_err(|e| profile_error(e, l))?;
        Ok(DeviceProfile::online(name, remote.public.clone()))
    }
}

#[derive(Default)]
pub(super) struct Devices {
    live: Vec<Device>,
    pub selected: Option<String>,
    checked: Option<u64>,
    failure: Option<(u64, String)>,
}
impl Devices {
    pub fn rows(&self, stack: &Stack, g: Group, l: Language) -> Result<Vec<Row>> {
        let saved = stack.saved_devices(g, l)?;
        let mut peers = self.live.clone();
        let owner = peers.iter().position(|p| p.owner).map(|i| peers.remove(i));
        let stored = stack.area(g).join("profiles/A-AmneziaVPN.conf").is_file();
        let mut rows = Vec::new();
        if stored || owner.is_some() {
            rows.push(Row {
                local: None,
                remote: owner,
                stored,
                owner: true,
            });
        }
        for local in saved {
            let at = peers.iter().position(|p| {
                Some(p.public.as_str()) == local.cached_key()
                    && DeviceName::parse(&p.name).is_ok_and(|n| n.key_id() == local.storage_id())
            });
            rows.push(Row {
                local: Some(local),
                remote: at.map(|i| peers.remove(i)),
                stored: true,
                owner: false,
            });
        }
        rows.extend(peers.into_iter().map(|remote| Row {
            local: None,
            remote: Some(remote),
            stored: false,
            owner: false,
        }));
        Ok(rows)
    }
    pub fn refresh(&mut self, stack: &Stack, g: Group) -> Result<()> {
        self.record_refresh(stack, g, stack.devices(g))
    }

    fn record_refresh(
        &mut self,
        stack: &Stack,
        g: Group,
        result: Result<Vec<Device>>,
    ) -> Result<()> {
        let at = profiles::now();
        let result = result.and_then(|devices| {
            stack.remember_device_names(g, &devices)?;
            Ok(devices)
        });
        match result {
            Ok(devices) => {
                self.live = devices;
                self.checked = Some(at);
                self.failure = None;
                Ok(())
            }
            Err(e) => {
                self.failure = Some((at, format!("{e:#}")));
                Err(e)
            }
        }
    }
    pub fn status(&self, l: Language) -> String {
        let checked = self
            .checked
            .map(|t| {
                format!(
                    "{} {}",
                    l.pick("Device list checked", "Список проверен"),
                    super::workspace::time(t)
                )
            })
            .unwrap_or_default();
        match &self.failure {
            Some((at, e)) => format!(
                "{} · {} · {e}\n{checked}",
                l.pick("Refresh failed", "Ошибка обновления"),
                super::workspace::time(*at)
            ),
            None => checked,
        }
    }
    pub fn index(&self, rows: &[Row]) -> Option<usize> {
        self.selected
            .as_ref()
            .and_then(|id| rows.iter().position(|r| r.id() == *id))
    }
    pub fn select(&mut self, row: &Row) {
        self.selected = Some(row.id());
    }

    pub fn add(&mut self, stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
        loop {
            let name = profiles::name(l, l.pick("Device name", "Имя устройства"))?;
            let id = name.key_id();
            let saved = self
                .rows(stack, g, l)?
                .into_iter()
                .find(|r| r.local.as_ref().is_some_and(|p| p.storage_id() == id));
            let mut session = None;
            let existing = if saved.is_some() {
                saved
            } else {
                let mut connection = stack.device_session(g)?;
                self.record_refresh(stack, g, connection.devices())?;
                session = Some(connection);
                self.rows(stack, g, l)?.into_iter().find(|r| {
                    r.remote.as_ref().is_some_and(|p| {
                        DeviceName::parse(&p.name).is_ok_and(|n| n.folded() == name.folded())
                    })
                })
            };
            if let Some(row) = existing {
                if ui::menu(
                    l,
                    name.as_str(),
                    l.pick(
                        "This device already has a profile.",
                        "Для устройства уже есть профиль.",
                    ),
                    &[
                        l.pick("Open existing device", "Открыть устройство"),
                        l.pick("Enter another name", "Ввести другое имя"),
                    ],
                )? == 1
                {
                    continue;
                }
                return self.card(stack, g, args, l, &row, None);
            }
            let mut guest = GuestProfile::new_device(name.clone());
            stack.save_with_session(
                g,
                std::slice::from_mut(&mut guest),
                None,
                &mut session,
                |_| {},
            )?;
            let public = guest.public().context("Missing issued key")?.to_owned();
            self.live.push(Device {
                name: name.to_string(),
                public: public.clone(),
                seen: 0,
                rx_bytes: None,
                tx_bytes: None,
                owner: false,
            });
            let row = self
                .rows(stack, g, l)?
                .into_iter()
                .find(|r| r.expected() == Some(public.as_str()))
                .context("Missing issued profile")?;
            return self.card(stack, g, args, l, &row, session);
        }
    }
    pub fn card(
        &mut self,
        stack: &Stack,
        g: Group,
        args: &Args,
        l: Language,
        origin: &Row,
        mut first: Option<DeviceSession>,
    ) -> Result<()> {
        self.select(origin);
        let mut focus = 0;
        loop {
            let rows = self.rows(stack, g, l)?;
            let Some(index) = self.index(&rows) else {
                self.selected = None;
                return ui::notice(
                    l,
                    origin.name(l),
                    l.pick(
                        "The selected device is no longer listed.",
                        "Выбранного устройства больше нет в списке.",
                    ),
                );
            };
            let row = &rows[index];
            let title = row.name(l).to_owned();
            let labels = actions(row.owner, l);
            let names = rows
                .iter()
                .enumerate()
                .map(|(i, entry)| {
                    let marker = if i == index { "› " } else { "  " };
                    format!("{marker}{}", entry.name(l))
                })
                .collect::<Vec<_>>()
                .join("\n");
            let mut info = format!("{title}\n{}", row.info(l));
            let status = self.status(l);
            if !status.is_empty() {
                info.push('\n');
                info.push_str(&status);
            }
            focus = match ui::select(l, &title, &info, &labels, focus, Some(&names)) {
                Ok(index) => index,
                Err(e) if e.is::<Back>() => return Ok(()),
                Err(e) => return Err(e),
            };
            let result = (|| -> Result<bool> {
                if row.owner {
                    if focus == 0 {
                        export_owner(stack, &[g], args, l)?;
                    }
                    return Ok(focus == 1);
                }
                match focus {
                    0 => {
                        if let Some(stamp) = show_qr(stack, g, l, row, &mut first)? {
                            if let Some(peer) = self
                                .live
                                .iter_mut()
                                .find(|peer| Some(peer.public.as_str()) == row.expected())
                            {
                                peer.seen = stamp;
                            }
                        }
                    }
                    1 => {
                        export(stack, g, args, l, &row.profile(stack, g, l)?)?;
                    }
                    2 => {
                        self.refresh(stack, g)?;
                        row.verified(&self.live, l)?;
                    }
                    3 => return self.revoke(stack, g, l, row),
                    _ => return Ok(true),
                }
                Ok(false)
            })();
            match result {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) if e.is::<Back>() => {}
                Err(e) => ui::notice(l, &title, &format!("{e:#}"))?,
            }
        }
    }
    fn revoke(&mut self, stack: &Stack, g: Group, l: Language, row: &Row) -> Result<bool> {
        let title = row.name(l);
        let revoke = l.pick("Revoke access", "Отозвать доступ");
        if ui::menu(l, title, "", &[l.pick("Back", "Назад"), revoke])? == 0 {
            return Ok(false);
        }
        self.refresh(stack, g)?;
        let peer = row.verified(&self.live, l)?;
        let question = format!(
            "{} {}?",
            l.pick("Revoke access for", "Отозвать доступ для"),
            peer.name
        );
        if ui::menu(l, title, &question, &[l.pick("Cancel", "Отмена"), revoke])? == 0 {
            return Ok(false);
        }
        let public = peer.public.clone();
        stack.revoke(g, &DeviceName::parse(&peer.name)?, &public)?;
        self.live.retain(|d| d.public != public);
        self.selected = None;
        ui::notice(l, title, l.pick("Access revoked", "Доступ отозван"))?;
        Ok(true)
    }
}
fn show_qr(
    stack: &Stack,
    group: Group,
    l: Language,
    row: &Row,
    first: &mut Option<DeviceSession>,
) -> Result<Option<u64>> {
    let path = row.profile(stack, group, l)?.qr(stack, group, l)?;
    let hint = l.pick(
        "Scan in AmneziaVPN, then select Connect.",
        "Отсканируйте в AmneziaVPN и нажмите «Подключиться».",
    );
    let mut observation = String::new();
    let mut seen = None;
    loop {
        let result = match desktop::open(&path) {
            Ok(()) => {
                if let (Some(session), Some(public)) = (first.take(), row.expected()) {
                    println!("{}\n{hint}\n{}", row.name(l), path.display());
                    observation = match handshake::observe(session, public, l) {
                        Ok(handshake::Observation::Cancelled) => return Ok(None),
                        Ok(sample) => {
                            if let handshake::Observation::Seen(stamp) = &sample {
                                seen = Some(*stamp);
                            }
                            sample.message(l)
                        }
                        Err(error) => format!("{error:#}"),
                    };
                }
                observation.clone()
            }
            Err(error) => format!("{error:#}"),
        };
        let body = format!("{hint}\n{}\n{result}", path.display());
        let actions = [
            l.pick("Back", "Назад"),
            l.pick("Open QR again", "Открыть QR ещё раз"),
        ];
        match ui::menu(l, row.name(l), &body, &actions) {
            Ok(0) => return Ok(seen),
            Ok(_) => {}
            Err(e) if e.is::<Back>() => return Ok(seen),
            Err(e) => return Err(e),
        }
    }
}

pub fn actions(owner: bool, l: Language) -> Vec<&'static str> {
    if owner {
        return vec![
            l.pick("Export owner profiles", "Сохранить профили владельца"),
            l.pick("Back", "Назад"),
        ];
    }
    vec![
        l.pick("Show QR code", "Показать QR-код"),
        l.pick(
            "Save file with instructions",
            "Сохранить файл с инструкцией",
        ),
        l.pick("Check device connection", "Проверить связь устройства"),
        l.pick("More actions", "Другие действия"),
        l.pick("Back", "Назад"),
    ]
}
pub(super) fn preview(row: &Row, l: Language) -> String {
    format!(
        "{}\n{}\n\n{}",
        row.name(l),
        row.info(l),
        actions(row.owner, l).join("\n")
    )
}
fn export(
    stack: &Stack,
    g: Group,
    args: &Args,
    l: Language,
    profile: &DeviceProfile,
) -> Result<()> {
    let filename = format!("{}.conf", profile.name.filename(true));
    let dest = export_path(&stack.store, args, Some(&filename), l)?;
    profile
        .export(stack, g, &dest)
        .map_err(|e| profile_error(e, l))?;
    let dir = dest.parent().context("Missing destination folder")?;
    let mut result = match sharing::save_instructions(&dest, l) {
        Ok(guide) => format!("{}\n{}", dest.display(), guide.display()),
        Err(e) => format!(
            "{}\n{} · {e:#}\n{}",
            dest.display(),
            l.pick("Could not save guide", "Не удалось сохранить инструкцию"),
            sharing::instructions(l)
        ),
    };
    if let Err(e) = stack.store.remember_export_folder(dir) {
        result.push_str(&format!("\n{e:#}"));
    }
    if ui::menu(
        l,
        l.pick("File saved", "Файл сохранён"),
        &result,
        &[
            l.pick("Open folder", "Открыть папку"),
            l.pick("Back", "Назад"),
        ],
    )? == 0
    {
        desktop::open(dir)?;
    }
    Ok(())
}
pub(super) fn export_owner(
    stack: &Stack,
    groups: &[Group],
    args: &Args,
    l: Language,
) -> Result<()> {
    let dir = export_path(&stack.store, args, None, l)?;
    for group in groups {
        stack.export_owner(*group, &dir)?;
    }
    stack.store.remember_export_folder(&dir)?;
    profiles::open_folder(&dir, l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use vpn_domain::Hosts;
    use vpn_platform::store::{self, Store};

    fn test_stack(root: &std::path::Path) -> Stack {
        Stack {
            store: Store::new(root.join("state")),
            hosts: Hosts::default(),
            batch: true,
        }
    }

    #[test]
    fn offline_selection_and_legacy_qr_use_only_the_saved_profile() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let stack = test_stack(temp.path());
        let group = Group::Direct;
        let mut devices = Devices::default();
        assert!(devices.rows(&stack, group, Language::En)?.is_empty());
        // A legacy backup has neither deployment.json nor a readable device name.
        // Any attempted gateway operation on this stack would fail.
        let name = DeviceName::parse("Phone")?;
        let path = stack.guest_file(group, &name);
        fs::create_dir_all(path.parent().unwrap())?;
        let conf = "[Interface]\nAddress = 10.1.1.2\nPrivateKey = test\nDNS = 1.1.1.1\nMTU = 1280\n[Peer]\nPublicKey = server\nPresharedKey = test\nEndpoint = example.org:443\nAllowedIPs = 0.0.0.0/0\nPersistentKeepalive = 25\n";
        fs::write(&path, conf)?;
        let rows = devices.rows(&stack, group, Language::En)?;
        assert_eq!(rows.len(), 1);
        devices.select(&rows[0]);
        let profile = rows[0].profile(&stack, group, Language::En)?;
        assert!(profile.qr(&stack, group, Language::En)?.is_file());
        let output = temp.path().join("export.conf");
        profile.export(&stack, group, &output)?;
        assert_eq!(fs::read_to_string(&output)?, conf);
        let reopened = devices.rows(&stack, group, Language::Ru)?;
        assert_eq!(devices.index(&reopened), Some(0));
        assert!(devices
            .rows(&stack, Group::Original, Language::En)?
            .is_empty());
        let owner = stack.area(group).join("profiles/A-AmneziaVPN.conf");
        fs::create_dir_all(owner.parent().unwrap())?;
        fs::write(owner, conf)?;
        let with_owner = devices.rows(&stack, group, Language::En)?;
        assert!(with_owner[0].owner);
        assert_eq!(devices.index(&with_owner), Some(1));
        assert_eq!(
            actions(true, Language::En),
            ["Export owner profiles", "Back"]
        );
        assert!(devices.checked.is_none());
        Ok(())
    }

    #[test]
    fn key_replacement_keeps_local_and_gateway_entries_separate() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let stack = test_stack(temp.path());
        stack.store.prepare()?;
        let name = DeviceName::parse("Phone")?;
        let g = Group::Original;
        let profile = stack.guest_file(g, &name);
        fs::create_dir_all(profile.parent().unwrap())?;
        fs::write(&profile, "saved profile")?;
        store::write_json(&profile.with_file_name("name.json"), &name.to_string())?;
        let key = stack
            .area(g)
            .join("keys")
            .join(format!("{}.json", name.key_id()));
        store::write_json(
            &key,
            &serde_json::json!( { "keys": { "private": "fixture", "public": "old" },
                    "confirmed": true }),
        )?;
        let peer = |public: &str| Device {
            name: "Phone".into(),
            public: public.into(),
            owner: false,
            seen: 100,
            rx_bytes: None,
            tx_bytes: None,
        };
        let mut devices = Devices::default();
        devices.record_refresh(&stack, g, Ok(vec![peer("old")]))?;
        let matched = devices.rows(&stack, g, Language::En)?;
        assert_eq!(matched.len(), 1);
        devices.select(&matched[0]);
        let last_check = devices.checked;
        assert!(devices
            .record_refresh(&stack, g, Err(anyhow::anyhow!("offline")))
            .is_err());
        assert_eq!(devices.checked, last_check);
        assert!(devices.status(Language::En).contains("Refresh failed"));
        let cached = devices.rows(&stack, g, Language::En)?;
        assert!(cached[0].stored && cached[0].info(Language::En).contains("Last seen"));
        assert_eq!(cached[0].remote.as_ref().unwrap().seen, 100);
        assert!(matched[0].verified(&devices.live, Language::En).is_ok());
        devices.record_refresh(&stack, g, Ok(vec![peer("new")]))?;
        let split = devices.rows(&stack, g, Language::En)?;
        assert_eq!(split.len(), 2);
        assert_eq!(devices.index(&split), Some(0));
        assert!(split[0].stored && split[0].remote.is_none());
        assert!(!split[1].stored);
        assert!(split[0].verified(&devices.live, Language::En).is_err());
        assert!(matched[0].verified(&devices.live, Language::En).is_err());
        assert!(split[1].verified(&devices.live, Language::En).is_ok());
        assert_eq!(fs::read_to_string(&profile)?, "saved profile");
        store::write_json(
            &key,
            &serde_json::json!({ "keys": { "private": "fixture", "public": "new" },
            "confirmed": true }),
        )?;
        let replaced = devices.rows(&stack, g, Language::En)?;
        assert_eq!(replaced.len(), 1);
        assert_eq!(devices.index(&replaced), None);
        devices.select(&split[1]);
        assert_eq!(devices.index(&replaced), Some(0));
        Ok(())
    }
}
