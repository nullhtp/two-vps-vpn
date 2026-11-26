use super::input::{export_path, field, Back};
use crate::{confirm, issue_profiles, profile_error, Args};
use anyhow::Result;
use std::{
    io::{self, IsTerminal},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use vpn_application::Stack;
use vpn_domain::{devices::MAX_DEVICES, numbered_names, DeviceName, Group, Language};
use vpn_platform::desktop;

fn name(l: Language, label: &str) -> Result<DeviceName> {
    loop {
        let raw = field(label)?;
        if let Ok(n) = DeviceName::parse(&raw) {
            if n.folded() != "owner" {
                return Ok(n);
            }
        }
        eprintln!("{}", l.pick("Use 1–48 letters, digits, spaces, - or _. Start and end with a letter or digit. Owner is reserved.",
            "Введите 1–48 букв, цифр, пробелов, дефисов или подчёркиваний. По краям нужна буква или цифра. Имя Owner занято."));
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(super) fn seen(stamp: u64, now: u64, l: Language) -> String {
    if stamp == 0 {
        return l.pick("No handshake recorded", "Пока нет данных").into();
    }
    let seconds = now.saturating_sub(stamp);
    let (amount, unit) = match seconds {
        0..60 => {
            return l
                .pick("Last seen just now", "Последняя связь только что")
                .into()
        }
        60..3600 => (seconds / 60, l.pick("min", "мин")),
        3600..86400 => (seconds / 3600, l.pick("h", "ч")),
        _ => (seconds / 86400, l.pick("d", "дн.")),
    };
    format!(
        "{} {amount} {unit} {}",
        l.pick("Last seen", "Последняя связь"),
        l.pick("ago", "назад")
    )
}
fn open_folder(dir: &Path, l: Language) -> Result<()> {
    println!("{} {}", l.pick("Folder", "Папка"), dir.display());
    if field(l.pick(
        "1 · Open folder   Enter · Back",
        "1 · Открыть папку   Enter · Назад",
    ))? == "1"
    {
        desktop::open(dir)?;
    }
    Ok(())
}
fn save_device(
    stack: &Stack,
    g: Group,
    n: &DeviceName,
    public: Option<&str>,
    args: &Args,
    l: Language,
) -> Result<()> {
    let filename = format!("{}.conf", n.filename(true));
    loop {
        let dest = export_path(&stack.store, args, Some(&filename), l)?;
        match stack
            .export_device(g, n, public, &dest)
            .map_err(|e| profile_error(e, l))
        {
            Ok(()) => {
                let dir = dest.parent().unwrap();
                println!("{} {}", l.pick("Saved", "Сохранено"), dest.display());
                stack.store.remember_export_folder(dir)?;
                return open_folder(dir, l);
            }
            Err(e) => {
                eprintln!(
                    "{} {} · {e:#}",
                    l.pick("Could not save", "Не удалось сохранить"),
                    dest.display()
                );
                if field(l.pick(
                    "1 · Choose another path   Enter · Back",
                    "1 · Выбрать другой путь   Enter · Назад",
                ))? != "1"
                {
                    return Ok(());
                }
            }
        }
    }
}
fn profile(
    stack: &Stack,
    g: Group,
    n: &DeviceName,
    public: Option<&str>,
    args: &Args,
    l: Language,
) -> Result<()> {
    loop {
        println!("\n{} · {n}", l.pick("Device profile", "Профиль устройства"));
        println!(
            "{}",
            l.pick(
                "In AmneziaVPN, tap + to scan a QR code or import a file.",
                "В AmneziaVPN нажмите «+», чтобы отсканировать QR или импортировать файл."
            )
        );
        println!(
            "{}",
            l.pick(
                "1 · Show QR   2 · Save .conf…   3 · Check device connection",
                "1 · Показать QR   2 · Сохранить .conf…   3 · Проверить связь устройства"
            )
        );
        if public.is_some() {
            println!("{}", l.pick("4 · Revoke access", "4 · Отозвать доступ"));
        }
        match field(l.pick("Enter · Back", "Enter · Назад"))?.as_str() {
            "1" | "2" if !stack.guest_file(g, n).is_file() => eprintln!(
                "{}",
                l.pick(
                    "Restore the backup containing this device's profile.",
                    "Восстановите копию, в которой есть профиль этого устройства."
                )
            ),
            "1" => {
                let qr = stack.qr_for(g, n, public)?;
                println!("{}", qr.display());
                if !io::stdout().is_terminal() {
                    continue;
                }
                if let Err(e) = desktop::open(&qr) {
                    eprintln!(
                        "{} · {e}",
                        l.pick("Open the file in your browser", "Откройте файл в браузере")
                    );
                }
            }
            "2" => {
                if let Err(e) = save_device(stack, g, n, public, args, l) {
                    if !e.is::<Back>() {
                        return Err(e);
                    }
                }
            }
            "3" => {
                let device = stack.devices(g)?.into_iter().find(|d| {
                    DeviceName::parse(&d.name).is_ok_and(|v| v.folded() == n.folded())
                        && public.is_none_or(|key| key == d.public)
                });
                match device {
                    Some(d) => println!("{}", seen(d.seen, now(), l)),
                    None => {
                        println!(
                            "{}",
                            l.pick(
                                "Device changed or revoked. Refresh the list.",
                                "Устройство изменено или отозвано. Обновите список."
                            )
                        );
                        return Ok(());
                    }
                }
            }
            "4" if public.is_some() => {
                confirm(
                    false,
                    l,
                    &format!(
                        "{} {n}?",
                        l.pick("Revoke access for", "Отозвать доступ для")
                    ),
                )?;
                stack.revoke(g, n, public.unwrap())?;
                println!("{} · {n}", l.pick("Access revoked", "Доступ отозван"));
                return Ok(());
            }
            "" => return Ok(()),
            _ => {}
        }
    }
}
pub(super) fn add(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
    let n = name(
        l,
        l.pick(
            "Device name (/back to cancel)",
            "Имя устройства (/назад для отмены)",
        ),
    )?;
    stack.share(g, std::slice::from_ref(&n))?;
    println!("{} · {n}", l.pick("Profile ready", "Профиль готов"));
    profile(stack, g, &n, None, args, l)
}
pub(super) fn batch(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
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
        if let Ok(n) = raw.parse::<usize>() {
            if (1..=MAX_DEVICES).contains(&n) {
                break n;
            }
        }
        eprintln!(
            "{}",
            l.pick(
                "Enter a number in the displayed range.",
                "Введите число в указанном диапазоне."
            )
        );
    };
    let names = loop {
        if let Ok(names) = numbered_names(prefix.as_str(), count, 1) {
            break names;
        }
        prefix = name(
            l,
            l.pick(
                "Shorter prefix (leave room for the number)",
                "Укоротите начало имени, оставив место для номера",
            ),
        )?;
    };
    let mut dir = export_path(&stack.store, args, None, l)?;
    let mut completed = 0;
    loop {
        match issue_profiles(stack, g, &names, Some(&dir), &mut completed, l) {
            Ok(()) => {
                stack.store.remember_export_folder(&dir)?;
                return open_folder(&dir, l);
            }
            Err(e) => eprintln!("{e:#}"),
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
fn owners(stack: &Stack, groups: &[Group], args: &Args, l: Language) -> Result<()> {
    loop {
        let dir = export_path(&stack.store, args, None, l)?;
        let result: Result<()> = groups.iter().try_for_each(|&g| {
            for path in stack.export_owner(g, &dir)? {
                println!("{}", path.display());
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                stack.store.remember_export_folder(&dir)?;
                return open_folder(&dir, l);
            }
            Err(e) => eprintln!(
                "{} · {e:#}",
                l.pick(
                    "Could not export owner profiles",
                    "Не удалось сохранить профили владельца"
                )
            ),
        }
        if field(l.pick(
            "1 · Choose another folder   Enter · Back",
            "1 · Выбрать другую папку   Enter · Назад",
        ))? != "1"
        {
            return Ok(());
        }
    }
}
pub(super) fn after_setup(stack: &Stack, args: &Args, l: Language) -> Result<()> {
    println!(
        "{}",
        l.pick(
            "Installation complete. Owner profiles are saved.",
            "Установка завершена. Профили владельца сохранены."
        )
    );
    match field(l.pick(
        "1 or Enter · Connect a device   2 · Export owner profiles   0 · Main menu",
        "1 или Enter · Подключить устройство   2 · Сохранить профили владельца   0 · В меню",
    ))?
    .as_str()
    {
        "" | "1" => add(stack, stack.group()?, args, l),
        "2" => owners(stack, &[Group::Direct, Group::Original], args, l),
        _ => Ok(()),
    }
}
pub(super) fn devices(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
    loop {
        let list = stack.devices(g)?;
        let now = now();
        for (i, d) in list.iter().enumerate() {
            let owner = if d.owner {
                l.pick(" · Owner", " · Владелец")
            } else {
                ""
            };
            println!("{}  {}{owner} · {}", i + 1, d.name, seen(d.seen, now, l));
        }
        let raw = field(l.pick(
            "Device number · R refresh · Enter back",
            "Номер устройства · R обновить · Enter назад",
        ))?;
        if raw.is_empty() {
            return Ok(());
        }
        if raw.eq_ignore_ascii_case("r") {
            continue;
        }
        let Some(d) = raw
            .parse::<usize>()
            .ok()
            .and_then(|v| v.checked_sub(1))
            .and_then(|i| list.get(i))
        else {
            eprintln!(
                "{}",
                l.pick("Choose a number from the list", "Выберите номер из списка")
            );
            continue;
        };
        if d.owner {
            println!("{}", stack.area(g).join("profiles").display());
            if field(l.pick(
                "1 · Export owner profiles   Enter · Back",
                "1 · Сохранить профили владельца   Enter · Назад",
            ))? == "1"
            {
                owners(stack, &[g], args, l)?;
            }
        } else {
            profile(
                stack,
                g,
                &DeviceName::parse(&d.name)?,
                Some(&d.public),
                args,
                l,
            )?;
        }
    }
}
