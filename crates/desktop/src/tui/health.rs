use super::{field, profiles::seen};
use anyhow::Result;
use std::io::Write;
use vpn_application::{
    health::{Gateway, ServerCheck},
    Stack,
};
use vpn_domain::Language;

pub(crate) fn display(checks: &[ServerCheck; 2], l: Language, mut out: impl Write) -> Result<()> {
    for check in checks {
        server(check, l, &mut out)?;
    }
    tunnel(checks, l, out)
}
fn server(check: &ServerCheck, l: Language, mut out: impl Write) -> Result<()> {
    let state = match &check.gateway {
        Gateway::NoSsh(_) => l.pick("SSH unavailable", "SSH недоступен").to_owned(),
        Gateway::NoStatus(_) => l
            .pick(
                "SSH available · gateway status unknown",
                "SSH доступен · состояние шлюза неизвестно",
            )
            .to_owned(),
        Gateway::Report(row) => {
            let gateway = if row["healthy"] == true {
                l.pick("gateway running", "шлюз работает")
            } else {
                l.pick("gateway needs attention", "сбой шлюза")
            };
            let last = seen(
                row["last_handshake"].as_u64().unwrap_or(0),
                row["time"].as_u64().unwrap_or(check.at),
                l,
            );
            format!(
                "{} · {gateway} · {last}",
                l.pick("SSH available", "SSH доступен")
            )
        }
    };
    writeln!(
        out,
        "{} {} · {state} · {:02}:{:02}:{:02} UTC",
        l.pick("Server", "Сервер"),
        check.role,
        check.at / 3600 % 24,
        check.at / 60 % 60,
        check.at % 60
    )?;
    Ok(())
}
fn tunnel(checks: &[ServerCheck; 2], l: Language, mut out: impl Write) -> Result<()> {
    let link = if checks.iter().all(ServerCheck::verified) {
        l.pick("verified", "связь подтверждена")
    } else if checks
        .iter()
        .any(|r| !matches!(r.gateway, Gateway::Report(_)))
    {
        l.pick(
            "unknown · both gateways must respond",
            "состояние неизвестно · нужны данные с обоих шлюзов",
        )
    } else {
        l.pick(
            "not verified · check the gateways and their last handshakes",
            "связь не подтверждена · проверьте шлюзы и время последнего обмена",
        )
    };
    writeln!(out, "{} A ↔ B · IPv6 · {link}", l.pick("Tunnel", "Туннель"))?;
    Ok(())
}

pub(super) fn run(stack: &Stack, l: Language) -> Result<()> {
    loop {
        println!(
            "{}",
            l.pick("Checking A and B over SSH…", "Проверяем A и B по SSH…")
        );
        let checks = stack.inspect_servers(|check| server(check, l, std::io::stdout()))?;
        tunnel(&checks, l, std::io::stdout())?;
        loop {
            match field(l.pick(
                "R · Check again   D · Details   Enter · Back",
                "R · Проверить снова   D · Подробности   Enter · Назад",
            ))?
            .to_ascii_lowercase()
            .as_str()
            {
                "r" => break,
                "d" => {
                    for check in &checks {
                        match &check.gateway {
                            Gateway::NoSsh(e) | Gateway::NoStatus(e) => {
                                println!("{} · {e:#}", check.role)
                            }
                            Gateway::Report(row) => println!("{} · {row}", check.role),
                        }
                    }
                }
                "" => return Ok(()),
                _ => continue,
            }
        }
    }
}
