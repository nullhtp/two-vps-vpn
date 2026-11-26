use super::{
    input::{export_path, field},
    profiles::{name, open_folder},
};
use crate::{issue_profiles, Args};
use anyhow::Result;
use std::collections::BTreeMap;
use vpn_application::{access::GuestProfile, Stack};
use vpn_domain::{deployment::Device, devices::MAX_DEVICES, DeviceName, Group, Language};

fn numbered_devices<'a>(prefix: &DeviceName, devices: &'a [Device]) -> BTreeMap<u64, &'a Device> {
    let prefix = format!("{}-", prefix.folded());
    devices
        .iter()
        .filter_map(|d| {
            let folded = DeviceName::parse(&d.name).ok()?.folded();
            let suffix = folded.strip_prefix(&prefix)?;
            let number: u64 = suffix.parse().ok()?;
            (number > 0 && suffix == format!("{number:02}")).then_some((number, d))
        })
        .collect()
}

fn preview<'a>(label: &str, names: impl Iterator<Item = &'a str>) {
    println!("{label}");
    let names: Vec<_> = names.collect();
    for row in names.chunks(4) {
        println!("  {}", row.join(" · "));
    }
}

pub(super) fn run(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
    let mut prefix = name(
        l,
        l.pick(
            "Name prefix (/back to cancel)",
            "Начало имени (/назад для отмены)",
        ),
    )?;
    let count = loop {
        let raw = field(&format!(
            "{} (1–{MAX_DEVICES})",
            l.pick("Number of devices", "Сколько устройств")
        ))?;
        if let Some(n) = raw
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_DEVICES).contains(n))
        {
            break n;
        }
        eprintln!(
            "{}",
            l.pick(
                "Enter a number in the displayed range.",
                "Введите число в указанном диапазоне."
            )
        );
    };
    let mut connection = stack.device_session(g)?;
    let devices = connection.devices()?;
    let mut session = Some(connection);
    let mut profiles = loop {
        let existing = numbered_devices(&prefix, &devices);
        let mut fresh = Vec::new();
        for number in (1u64..).filter(|n| !existing.contains_key(n)) {
            let Ok(candidate) = DeviceName::parse(&format!("{prefix}-{number:02}")) else {
                break;
            };
            if !stack.guest_file(g, &candidate).is_file() {
                fresh.push(GuestProfile::new_device(candidate));
                if fresh.len() == count {
                    break;
                }
            }
        }
        let copies: Vec<_> = existing.values().take(count).collect();
        let can_create = fresh.len() == count;
        if can_create {
            preview(
                l.pick("New devices", "Новые устройства"),
                fresh.iter().map(|p| p.name.as_str()),
            );
            if copies.is_empty() {
                break fresh;
            }
        }
        if !copies.is_empty() {
            preview(
                l.pick("Existing devices", "Ранее выданные профили"),
                copies.iter().map(|d| d.name.as_str()),
            );
        }
        let choice = if can_create {
            field(l.pick("1 or Enter · Create the new devices   2 · Save the listed existing profiles   /back · Cancel",
                "1 или Enter · Создать новые устройства   2 · Сохранить перечисленные прежние профили   /назад · Отмена"))?
        } else if copies.is_empty() {
            String::new()
        } else {
            field(l.pick("1 or Enter · Shorten the prefix for new devices   2 · Save the listed existing profiles   /back · Cancel",
                "1 или Enter · Укоротить начало имени для новых устройств   2 · Сохранить перечисленные прежние профили   /назад · Отмена"))?
        };
        match choice.as_str() {
            "" | "1" if can_create => break fresh,
            "" | "1" => {
                prefix = name(
                    l,
                    l.pick(
                        "Shorter prefix (leave room for the number)",
                        "Укоротите начало имени, оставив место для номера",
                    ),
                )?
            }
            "2" => {
                break copies
                    .into_iter()
                    .map(|d| {
                        Ok(GuestProfile::copy(
                            DeviceName::parse(&d.name)?,
                            d.public.clone(),
                        ))
                    })
                    .collect::<Result<_>>()?
            }
            _ => continue,
        }
    };
    let mut dir = export_path(&stack.store, args, None, l)?;
    let mut completed = 0;
    loop {
        match issue_profiles(
            stack,
            g,
            &mut profiles,
            Some(&dir),
            &mut completed,
            &mut session,
            l,
        ) {
            Ok(()) => {
                stack.store.remember_export_folder(&dir)?;
                return open_folder(&dir, l);
            }
            Err(e) => {
                session.take();
                eprintln!("{e:#}");
            }
        }
        match field(l.pick(
            "1 · Retry remaining devices   2 · Save all to another folder   Enter · Back",
            "1 · Повторить оставшиеся   2 · Сохранить все в другую папку   Enter · Назад",
        ))?
        .as_str()
        {
            "1" => {}
            "2" => {
                dir = export_path(&stack.store, args, None, l)?;
                completed = 0;
            }
            _ => return Ok(()),
        }
    }
}
