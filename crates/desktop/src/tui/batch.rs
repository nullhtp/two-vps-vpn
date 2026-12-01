use super::{
    controller as ui,
    input::{export_path, field, options},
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
    let label = if ui::interactive() {
        l.pick("Name prefix", "Начало имени")
    } else {
        l.pick(
            "Name prefix (/back to cancel)",
            "Начало имени (/назад для отмены)",
        )
    };
    let mut prefix = name(l, label)?;
    let count = loop {
        let label = format!(
            "{} (1–{MAX_DEVICES})",
            l.pick("Number of devices", "Сколько устройств")
        );
        let raw = if ui::interactive() {
            ui::edit(l, &label, "")?
        } else {
            field(&label)?
        };
        if let Some(n) = raw
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_DEVICES).contains(n))
        {
            break n;
        }
        let error = l.pick(
            "Enter a number in the displayed range.",
            "Введите число в указанном диапазоне.",
        );
        if ui::interactive() {
            ui::notice(l, &label, error)?;
        } else {
            eprintln!("{error}");
        }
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
                if ui::interactive() {
                    let names = fresh
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui::menu(
                        l,
                        l.pick("New devices", "Новые устройства"),
                        &names,
                        &[l.pick("Continue", "Продолжить")],
                    )?;
                }
                break fresh;
            }
        }
        if !copies.is_empty() {
            preview(
                l.pick("Existing devices", "Ранее выданные профили"),
                copies.iter().map(|d| d.name.as_str()),
            );
        }
        let choice = if ui::interactive() && !copies.is_empty() {
            let new = fresh
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let old = copies
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let info = format!(
                "{}\n{new}\n{}\n{old}",
                l.pick("New devices", "Новые устройства"),
                l.pick("Existing profiles", "Сохранённые профили")
            );
            let primary = if can_create {
                l.pick("Create new devices", "Создать устройства")
            } else {
                l.pick("Shorten prefix", "Укоротить начало имени")
            };
            (ui::menu(
                l,
                l.pick("Add a batch", "Добавить несколько"),
                &info,
                &[
                    primary,
                    l.pick("Save existing profiles", "Сохранить прежние профили"),
                ],
            )? + 1)
                .to_string()
        } else if can_create {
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
        let message = match issue_profiles(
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
                format!("{e:#}")
            }
        };
        match options(
            l,
            l.pick("Batch interrupted", "Выдача прервана"),
            &message,
            &[
                l.pick("Retry remaining devices", "Повторить оставшиеся"),
                l.pick("Save to another folder", "Выбрать другую папку"),
                l.pick("Back", "Назад"),
            ],
            l.pick(
                "1 · Retry remaining devices   2 · Save all to another folder   Enter · Back",
                "1 · Повторить оставшиеся   2 · Сохранить все в другую папку   Enter · Назад",
            ),
        )?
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
