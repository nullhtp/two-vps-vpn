use super::{field, profiles};
use crate::Args;
use anyhow::Result;
use vpn_application::{saved::DeviceProfile, Stack};
use vpn_domain::{DeviceName, Group, Language};

enum Entry {
    Owner,
    Guest(DeviceProfile),
}
fn saved(stack: &Stack, g: Group, l: Language) -> Result<Vec<(Entry, Option<u64>)>> {
    let mut rows = Vec::new();
    if stack.area(g).join("profiles/A-AmneziaVPN.conf").is_file() {
        rows.push((Entry::Owner, None));
    }
    rows.extend(
        stack
            .saved_devices(g, l)?
            .into_iter()
            .map(|d| (Entry::Guest(d), None)),
    );
    Ok(rows)
}
fn online(stack: &Stack, g: Group) -> Result<Vec<(Entry, Option<u64>)>> {
    let devices = stack.devices(g)?;
    stack.remember_device_names(g, &devices)?;
    devices
        .into_iter()
        .map(|d| {
            let entry = if d.owner {
                Entry::Owner
            } else {
                Entry::Guest(DeviceProfile::online(DeviceName::parse(&d.name)?, d.public))
            };
            Ok((entry, Some(d.seen)))
        })
        .collect()
}
pub(super) fn run(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
    let mut live = false;
    loop {
        let rows = if live {
            match online(stack, g) {
                Ok(rows) => rows,
                Err(err) => {
                    eprintln!(
                        "{} · {err:#}",
                        l.pick(
                            "Could not read the gateway. Showing saved profiles.",
                            "Не удалось получить список со шлюза. Показаны сохранённые профили."
                        )
                    );
                    live = false;
                    saved(stack, g, l)?
                }
            }
        } else {
            saved(stack, g, l)?
        };
        println!(
            "{}",
            if live {
                l.pick("Devices on the gateway", "Устройства на шлюзе")
            } else {
                l.pick(
                    "Saved on this computer · access status unknown",
                    "Сохранены на этом компьютере · статус доступа неизвестен",
                )
            }
        );
        if rows.is_empty() {
            println!(
                "{}",
                l.pick(
                    "No profiles in this list.",
                    "В этом списке пока нет профилей."
                )
            );
        }
        for (i, (entry, stamp)) in rows.iter().enumerate() {
            let label = match entry {
                Entry::Owner => l.pick("Owner", "Владелец"),
                Entry::Guest(d) => d.name.as_str(),
            };
            let seen = stamp
                .map(|s| format!(" · {}", profiles::seen(s, profiles::now(), l)))
                .unwrap_or_default();
            println!("{}  {label}{seen}", i + 1);
        }
        let raw = field(l.pick(
            "Device number · R live status and revocation · L saved profiles · Enter back",
            "Номер устройства · R связь и отзыв на сервере · L сохранённые профили · Enter назад",
        ))?;
        match raw.to_ascii_lowercase().as_str() {
            "" => return Ok(()),
            "r" => {
                live = true;
                continue;
            }
            "l" => {
                live = false;
                continue;
            }
            _ => {}
        }
        match raw
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| rows.get(i))
        {
            Some((Entry::Owner, _)) => profiles::owners(stack, &[g], args, l)?,
            Some((Entry::Guest(d), _)) => profiles::profile(stack, g, d, args, l, None)?,
            None => eprintln!(
                "{}",
                l.pick("Choose a number from the list", "Выберите номер из списка")
            ),
        }
    }
}
