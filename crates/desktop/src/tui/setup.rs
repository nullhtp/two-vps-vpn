use super::{
    input::{field, with_default},
    profiles,
};
use crate::{approved, describe, progress, Args};
use anyhow::Result;
use vpn_application::Stack;
use vpn_domain::{hosts::valid_host, Hosts, Language, Role};

fn server(role: Role, previous: &Hosts, l: Language) -> Result<(String, Option<u16>)> {
    let (old, port) = previous.endpoint(role);
    let (old_login, addr) = old
        .rsplit_once('@')
        .unwrap_or((if old.is_empty() { "root" } else { "" }, old));
    let location = match role {
        Role::A => l.pick("Russia", "Россия"),
        Role::B => l.pick("abroad", "за рубежом"),
    };
    let label = format!(
        "{} {role} · {location} · {}",
        l.pick("Server", "Сервер"),
        l.pick("IP or SSH alias", "IP или псевдоним SSH")
    );
    let host = loop {
        let value = with_default(&label, addr)?;
        let host = value.rsplit_once('@').map_or(value.as_str(), |(_, h)| h);
        if value.matches('@').count() <= 1 && valid_host(host) && valid_host(&value) {
            break value;
        }
        eprintln!(
            "{}",
            l.pick(
                "Enter a server IP or an SSH alias.",
                "Введите IP-адрес или псевдоним SSH."
            )
        );
    };
    let (login, host) = host.rsplit_once('@').unwrap_or((old_login, &host));
    let endpoint = loop {
        let user = with_default(
            l.pick(
                "SSH login (- for SSH settings)",
                "Логин SSH (- для настроек SSH)",
            ),
            login,
        )?;
        if user.is_empty() || user == "-" {
            break host.to_owned();
        }
        if valid_host(&user) && !user.contains(['@', ':', '[', ']']) {
            break format!("{user}@{host}");
        }
        eprintln!("{}", l.pick("Enter an SSH login.", "Введите логин SSH."));
    };
    let default = port.map(|p| p.to_string()).unwrap_or_default();
    let port = loop {
        let text = with_default(
            l.pick(
                "SSH port (1–65535, - for SSH settings)",
                "Порт SSH (1–65535, - для настроек SSH)",
            ),
            &default,
        )?;
        if text.is_empty() || text == "-" {
            break None;
        }
        if let Some(port) = text.parse::<u16>().ok().filter(|p| *p != 0) {
            break Some(port);
        }
        eprintln!(
            "{} {role} · {}",
            l.pick("Server", "Сервер"),
            l.pick(
                "Enter an SSH port from 1 to 65535.",
                "Введите порт SSH от 1 до 65535."
            )
        );
    };
    Ok((endpoint, port))
}
pub(super) fn run(stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
    println!("{}",l.pick("Enter SSH access for each server. OpenSSH prompts for passwords locally. /back returns to the menu.",
        "Введите данные SSH. Пароль запросит OpenSSH на этом компьютере. /назад вернёт в меню."));
    let mut candidate = Stack {
        store: stack.store.clone(),
        hosts: stack.hosts.clone(),
        batch: stack.batch,
    };
    'edit: loop {
        let previous = candidate.hosts.clone();
        (candidate.hosts.a, candidate.hosts.a_port) = server(Role::A, &previous, l)?;
        (candidate.hosts.b, candidate.hosts.b_port) = server(Role::B, &previous, l)?;
        candidate.hosts.interactive_login = true;
        if !candidate.hosts.same_endpoints(&previous) {
            candidate.hosts.profile_store = None;
        }
        candidate.hosts.validate()?;
        loop {
            let attempt = (|| -> Result<bool> {
                let (session, plan) =
                    progress::run(l, |report| candidate.plan_with(&args.sni, report))?;
                describe(&plan, l);
                if !approved(
                    l,
                    l.pick("Install with these ports?", "Установить с этими портами?"),
                )? {
                    return Ok(false);
                }
                progress::run(l, |report| {
                    candidate.install_with(
                        session,
                        args.image.as_deref(),
                        args.image_sha256.as_deref(),
                        &plan,
                        report,
                    )
                })?;
                Ok(true)
            })();
            match attempt {
                Ok(true) => {
                    stack.hosts = candidate.hosts;
                    return profiles::after_setup(stack, args, l);
                }
                Ok(false) => return Ok(()),
                Err(e) => {
                    eprintln!(
                        "{} · {e:#}",
                        l.pick("Setup interrupted", "Настройка прервана")
                    );
                    stack.hosts = crate::hosts(args, &stack.store)?;
                }
            }
            match field(l.pick(
                "1 · Retry   2 · Edit addresses   Enter · Back",
                "1 · Повторить   2 · Исправить адреса   Enter · Назад",
            ))?
            .as_str()
            {
                "1" => {}
                "2" => continue 'edit,
                _ => return Ok(()),
            }
        }
    }
}
