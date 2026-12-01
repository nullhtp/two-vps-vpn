mod batch;
mod controller;
mod devices;
mod guests;
mod handshake;
pub(crate) mod health;
mod input;
mod pair_form;
mod profiles;
mod setup;
mod workspace;
use super::{ask, backup_action, routes, Args};
use anyhow::Result;
use input::{field, Back};
use std::{io, path::Path};
use vpn_application::Stack;
use vpn_domain::{Group, Language, Role};

const ITEMS: &[(&str, &str)] = &[
    ("Set up two servers", "Настроить два сервера"),
    ("Add a device", "Добавить устройство"),
    ("Add a batch", "Добавить несколько"),
    ("Devices", "Устройства"),
    ("Check VPN", "Проверить VPN"),
    ("Look up a website", "Проверить сайт"),
    ("Servers", "Серверы"),
    ("Encrypted backup", "Резервная копия"),
    ("Restore a backup", "Восстановить копию"),
];
enum Choice {
    Item(usize),
    Language,
    Quit,
}
fn visible_items(known: bool) -> &'static [usize] {
    if known {
        &[1, 3, 4, 2, 5, 7, 6]
    } else {
        &[0, 8]
    }
}
fn home_status(l: Language, known: bool) -> &'static str {
    if known {
        l.pick("Server settings saved", "Настройки серверов сохранены")
    } else {
        l.pick(
            "Set up two servers or restore a backup",
            "Настройте два сервера или восстановите копию",
        )
    }
}
fn line_menu(l: Language, known: bool) -> Result<Choice> {
    let visible = visible_items(known);
    let status = home_status(l, known);
    println!("{status}");
    for (i, &item) in visible.iter().enumerate() {
        let (en, ru) = ITEMS[item];
        println!("{}  {}", i + 1, l.pick(en, ru));
    }
    loop {
        let v = ask(&format!(
            "1–{} · {}",
            visible.len(),
            l.pick("L language · Q quit", "L язык · Q выход")
        ))?;
        match v.to_lowercase().as_str() {
            "l" => return Ok(Choice::Language),
            "q" | "" => return Ok(Choice::Quit),
            n => {
                if let Some(&item) = n
                    .parse::<usize>()
                    .ok()
                    .and_then(|v| v.checked_sub(1))
                    .and_then(|i| visible.get(i))
                {
                    return Ok(Choice::Item(item));
                }
            }
        }
    }
}
fn backup_scope(l: Language) {
    println!("{}", l.pick(
        "This archive restores the profiles, keys and settings on this computer. Restoring a VPS also requires a backup of its server volumes and configuration.",
        "Этот архив восстанавливает профили, ключи и настройки компьютера. Для восстановления VPS нужны отдельные копии серверных томов и конфигурации."
    ));
}
fn restore(stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
    backup_scope(l);
    let mut folder = stack.store.backup_folder()?;
    let archive = loop {
        let raw = field(l.pick(
            "Backup file · ? choose a file · Enter back",
            "Файл копии · ? выбрать файл · Enter назад",
        ))?;
        let path = match raw.as_str() {
            "" => return Ok(()),
            "?" => match input::browse(&folder, true, l) {
                Ok(path) => path,
                Err(e) if e.is::<Back>() => continue,
                Err(e) => {
                    eprintln!("{e:#}");
                    continue;
                }
            },
            _ => input::path(&raw)?,
        };
        if let Some(parent) = path.parent() {
            folder = parent.to_owned();
        }
        match vpn_platform::backup::check_archive(&path, l) {
            Ok(()) => break path,
            Err(e) => eprintln!("{} · {e:#}", path.display()),
        }
    };
    let mut config = args.ssh_config.clone();
    if config.is_none() {
        loop {
            let value = field(l.pick(
                "SSH config on this computer (Enter to keep current SSH settings)",
                "SSH-конфиг на этом компьютере (Enter для текущих настроек SSH)",
            ))?;
            if value.is_empty() {
                break;
            }
            let path = input::path(&value)?;
            if path.is_file() {
                config = Some(path);
                break;
            }
            eprintln!(
                "{}",
                l.pick(
                    "File not found. Enter the path again.",
                    "Файл не найден. Проверьте путь."
                )
            );
        }
    }
    backup_action(&stack.store, &archive, false, l, config.as_deref())?;
    stack.hosts = super::hosts(args, &stack.store)?;
    println!(
        "{}",
        stack
            .store
            .language()
            .pick("Backup restored", "Копия восстановлена")
    );
    Ok(())
}
fn item(i: usize, stack: &mut Stack, args: &Args, l: Language, g: Group) -> Result<()> {
    match i {
        0 => setup::run(stack, args, l)?,
        1 => profiles::add(stack, g, args, l)?,
        2 => batch::run(stack, g, args, l)?,
        3 => devices::run(stack, g, args, l)?,
        4 => health::run(stack, l)?,
        5 => routes::show(
            stack,
            g,
            &field(l.pick("Website or IP", "Сайт или IP"))?,
            l,
            io::stdout(),
        )?,
        6 => {
            for role in [Role::A, Role::B] {
                let (host, port) = stack.hosts.endpoint(role);
                println!(
                    "{role} · {host}{}",
                    port.map(|p| format!(" · SSH {p}")).unwrap_or_default()
                );
            }
            println!(
                "{}",
                match g {
                    Group::Direct => l.pick(
                        "New profiles use VPN on A",
                        "Новые профили используют VPN на A"
                    ),
                    Group::Original => l.pick(
                        "New profiles use VPN on B via A",
                        "Новые профили используют VPN на B через A"
                    ),
                }
            );
            match field(l.pick(
                "1 · Run setup again   2 · Profile group   Enter · Back",
                "1 · Повторить установку   2 · Группа профилей   Enter · Назад",
            ))?
            .as_str()
            {
                "1" => setup::run(stack, args, l)?,
                "2" => match field(l.pick(
                    "1 · VPN ends on A (Russia)   2 · VPN ends on B via A   Enter · Back",
                    "1 · VPN завершается на A (Россия)   2 · VPN на B через A   Enter · Назад",
                ))?
                .as_str()
                {
                    "1" => stack.select(Group::Direct)?,
                    "2" => stack.select(Group::Original)?,
                    _ => {}
                },
                _ => {}
            }
        }
        7 => match field(l.pick(
            "1 · Save backup   2 · Restore   Enter · Back",
            "1 · Сохранить копию   2 · Восстановить   Enter · Назад",
        ))?
        .as_str()
        {
            "1" => {
                backup_scope(l);
                let path = field(l.pick("Archive path", "Путь к архиву"))?;
                if !path.is_empty() {
                    backup_action(&stack.store, Path::new(&path), true, l, None)?;
                }
            }
            "2" => restore(stack, args, l)?,
            _ => {}
        },
        8 => restore(stack, args, l)?,
        _ => unreachable!(),
    }
    Ok(())
}
pub fn run(original: &Stack, args: &Args, mut l: Language) -> Result<()> {
    let mut stack = Stack {
        store: original.store.clone(),
        hosts: original.hosts.clone(),
        batch: original.batch,
    };
    if controller::interactive() {
        return workspace::run(&mut stack, args, l);
    }
    loop {
        let known =
            stack.hosts.validate().is_ok() && stack.root().join("deployment.json").is_file();
        let group = stack.group()?;
        match line_menu(l, known)? {
            Choice::Quit => return Ok(()),
            Choice::Language => {
                l = if l == Language::En {
                    Language::Ru
                } else {
                    Language::En
                };
                stack.store.set_language(l)?;
            }
            Choice::Item(i) => {
                let completed = match item(i, &mut stack, args, l, group) {
                    Ok(()) => true,
                    Err(e) if e.is::<Back>() => continue,
                    Err(e) => {
                        eprintln!("{e:#}");
                        false
                    }
                };
                l = stack.store.language();
                if !completed || matches!(i, 5 | 7 | 8) {
                    ask(l.pick("Press Enter to continue.", "Нажмите Enter для возврата."))?;
                }
            }
        }
    }
}
