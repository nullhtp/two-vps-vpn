use super::input::{export_path, field, Back};
use crate::{profile_error, Args};
use anyhow::{Context, Result};
use std::{
    io::{self, IsTerminal},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use vpn_application::{
    access::{DeviceSession, GuestProfile},
    saved::DeviceProfile,
    Stack,
};
use vpn_domain::{DeviceName, Group, Language};
use vpn_platform::{desktop, sharing};

pub(super) fn name(l: Language, label: &str) -> Result<DeviceName> {
    let mut previous = String::new();
    loop {
        let raw = if super::controller::interactive() {
            super::controller::edit(l, label, &previous)?
        } else {
            field(label)?
        };
        if let Ok(n) = DeviceName::parse(&raw) {
            if n.folded() != "owner" {
                return Ok(n);
            }
        }
        let message = l.pick("Use 1–48 letters, digits, spaces, - or _. Start and end with a letter or digit. Owner is reserved.",
            "Введите 1–48 букв, цифр, пробелов, дефисов или подчёркиваний. По краям нужна буква или цифра. Имя Owner занято.");
        if super::controller::interactive() {
            super::controller::notice(l, label, message)?;
            previous = raw;
        } else {
            eprintln!("{message}");
        }
    }
}
pub(super) fn now() -> u64 {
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
pub(super) fn open_folder(dir: &Path, l: Language) -> Result<()> {
    if super::controller::interactive() {
        let actions = [
            l.pick("Open folder", "Открыть папку"),
            l.pick("Back", "Назад"),
        ];
        if super::controller::menu(
            l,
            l.pick("Saved", "Сохранено"),
            &dir.display().to_string(),
            &actions,
        )? == 0
        {
            desktop::open(dir)?;
        }
        return Ok(());
    }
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
    device: &DeviceProfile,
    args: &Args,
    l: Language,
) -> Result<bool> {
    let filename = format!("{}.conf", device.name.filename(true));
    loop {
        let dest = export_path(&stack.store, args, Some(&filename), l)?;
        match device
            .export(stack, g, &dest)
            .map_err(|e| profile_error(e, l))
        {
            Ok(()) => {
                let dir = dest.parent().unwrap();
                println!("{} {}", l.pick("Saved", "Сохранено"), dest.display());
                stack.store.remember_export_folder(dir)?;
                match sharing::save_instructions(&dest, l) {
                    Ok(path) => println!(
                        "{} {}",
                        l.pick(
                            "Send this guide with the profile",
                            "Передайте эту инструкцию вместе с профилем"
                        ),
                        path.display()
                    ),
                    Err(err) => eprintln!(
                        "{} · {err:#}\n{}",
                        l.pick(
                            "Could not save the guide",
                            "Не удалось сохранить инструкцию"
                        ),
                        sharing::instructions(l)
                    ),
                }
                open_folder(dir, l)?;
                return Ok(true);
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
                    return Ok(false);
                }
            }
        }
    }
}
pub(super) fn profile(
    stack: &Stack,
    g: Group,
    device: &DeviceProfile,
    args: &Args,
    l: Language,
    mut session: Option<DeviceSession>,
) -> Result<()> {
    let n = &device.name;
    let mut auto_check = device.public().is_some();
    loop {
        println!("\n{} · {n}", l.pick("Device profile", "Профиль устройства"));
        println!(
            "{}",
            l.pick(
                "1 · Phone nearby — show QR",
                "1 · Телефон рядом — показать QR"
            )
        );
        println!(
            "{}",
            l.pick(
                "2 · Send access — save .conf and instructions",
                "2 · Отправить доступ — сохранить .conf и инструкцию"
            )
        );
        if device.public().is_some() {
            println!(
                "{}",
                l.pick(
                    "3 · Check device connection   4 · Revoke access",
                    "3 · Проверить связь устройства   4 · Отозвать доступ"
                )
            );
        } else {
            println!(
                "{}",
                l.pick(
                    "Saved on this computer · access status unknown",
                    "Сохранён на этом компьютере · статус доступа неизвестен"
                )
            );
        }
        let action = field(l.pick("Enter · Back", "Enter · Назад"))?;
        if let Some(public) = device
            .public()
            .filter(|_| matches!(action.as_str(), "1" | "2") && !stack.guest_file(g, n).is_file())
        {
            let mut guest = GuestProfile::copy(n.clone(), public.to_owned());
            if let Err(err) = stack.save_with_session(
                g,
                std::slice::from_mut(&mut guest),
                None,
                &mut session,
                |_| {},
            ) {
                eprintln!("{err:#}");
                continue;
            }
        }
        match action.as_str() {
            "1" => {
                let qr = device.qr(stack, g, l)?;
                println!("{}", qr.display());
                if io::stdout().is_terminal() {
                    if let Err(err) = desktop::open(&qr) {
                        eprintln!(
                            "{} · {err}",
                            l.pick("Open the file in your browser", "Откройте файл в браузере")
                        );
                    }
                }
            }
            "2" => match save_device(stack, g, device, args, l) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) if err.is::<Back>() => continue,
                Err(err) => return Err(err),
            },
            "3" if device.public().is_some() => {}
            "4" if device.public().is_some() => {
                if crate::approved(
                    l,
                    &format!(
                        "{} {n}?",
                        l.pick("Revoke access for", "Отозвать доступ для")
                    ),
                )? {
                    stack.revoke(g, n, device.public().unwrap())?;
                    println!("{} · {n}", l.pick("Access revoked", "Доступ отозван"));
                    return Ok(());
                }
                continue;
            }
            "" => return Ok(()),
            _ => continue,
        }
        if let Some(public) = device.public().filter(|_| auto_check || action == "3") {
            auto_check = false;
            match session.take().map_or_else(|| stack.device_session(g), Ok) {
                Ok(s) => super::handshake::wait(s, public, l)?,
                Err(err) => eprintln!(
                    "{} · {err:#}",
                    l.pick(
                        "Gateway unavailable. Check again later.",
                        "Шлюз недоступен. Попробуйте проверить позже."
                    )
                ),
            }
        }
    }
}
pub(super) fn add(stack: &Stack, g: Group, args: &Args, l: Language) -> Result<()> {
    let label = l.pick(
        "Device name (/back to cancel)",
        "Имя устройства (/назад для отмены)",
    );
    let mut n = name(l, label)?;
    let mut connection = stack.device_session(g)?;
    let devices = connection.devices()?;
    let mut session = Some(connection);
    loop {
        if let Some(d) = devices
            .iter()
            .find(|d| DeviceName::parse(&d.name).is_ok_and(|v| v.folded() == n.folded()))
        {
            println!(
                "{} · {}",
                d.name,
                l.pick(
                    "This device already has a profile.",
                    "Для этого устройства уже есть профиль."
                )
            );
            match field(l.pick(
                "1 · Open existing profile   2 · Enter another name   Enter · Back",
                "1 · Открыть существующий профиль   2 · Ввести другое имя   Enter · Назад",
            ))?
            .as_str()
            {
                "1" => {
                    return profile(
                        stack,
                        g,
                        &DeviceProfile::online(DeviceName::parse(&d.name)?, d.public.clone()),
                        args,
                        l,
                        session,
                    )
                }
                "2" => {
                    n = name(l, label)?;
                    continue;
                }
                _ => return Ok(()),
            }
        }
        let mut guest = GuestProfile::new_device(n.clone());
        stack.save_with_session(
            g,
            std::slice::from_mut(&mut guest),
            None,
            &mut session,
            |_| {},
        )?;
        println!("{} · {n}", l.pick("Profile ready", "Профиль готов"));
        let public = guest
            .public()
            .context("Missing issued device identity")?
            .to_owned();
        return profile(
            stack,
            g,
            &DeviceProfile::online(n, public),
            args,
            l,
            session,
        );
    }
}
pub(super) fn owners(stack: &Stack, groups: &[Group], args: &Args, l: Language) -> Result<()> {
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
