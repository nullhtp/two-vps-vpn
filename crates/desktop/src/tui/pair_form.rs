use super::{controller as ui, input::Back};
use crate::{progress, Args};
use anyhow::Result;
use vpn_application::{InstallEvent, Stack};
use vpn_domain::{hosts::valid_host, Hosts, Language, Role};

struct Endpoint {
    address: String,
    login: String,
    port: String,
    expanded: bool,
}
impl Endpoint {
    fn new(hosts: &Hosts, role: Role) -> Self {
        let (endpoint, port) = hosts.endpoint(role);
        let (login, address) = endpoint
            .rsplit_once('@')
            .unwrap_or((if endpoint.is_empty() { "root" } else { "" }, endpoint));
        Self {
            address: address.to_owned(),
            login: login.to_owned(),
            port: port.map(|n| n.to_string()).unwrap_or_default(),
            expanded: false,
        }
    }
    fn value(&self, i: usize, l: Language) -> Result<(String, Option<u16>), (Field, &'static str)> {
        if !valid_host(&self.address) || self.address.contains('@') {
            return Err((
                Field::Address(i),
                l.pick("Enter an IP or SSH alias", "Введите IP или псевдоним SSH"),
            ));
        }
        let address = if self.login.is_empty() || self.login == "-" {
            self.address.clone()
        } else {
            if !valid_host(&self.login) || self.login.contains(['@', ':', '[', ']']) {
                return Err((
                    Field::Login(i),
                    l.pick("Invalid SSH login", "Проверьте логин SSH"),
                ));
            }
            format!("{}@{}", self.login, self.address)
        };
        let port = if self.port.is_empty() || self.port == "-" {
            None
        } else {
            let port = self.port.parse::<u16>().ok().filter(|n| *n > 0).ok_or((
                Field::Port(i),
                l.pick(
                    "Enter an SSH port from 1 to 65535",
                    "Введите порт SSH от 1 до 65535",
                ),
            ))?;
            Some(port)
        };
        Ok((address, port))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Address(usize),
    Ssh(usize),
    Login(usize),
    Port(usize),
    Review,
    Back,
}
fn role(i: usize, l: Language) -> &'static str {
    if i == 0 {
        l.pick(
            "A · Entrance server (Russia)",
            "A · Входной сервер (Россия)",
        )
    } else {
        l.pick(
            "B · Exit server (abroad)",
            "B · Выходной сервер (за рубежом)",
        )
    }
}
pub(super) fn run(stack: &mut Stack, args: &Args, l: Language) -> Result<Option<bool>> {
    let title = l.pick("Set up two servers", "Настроить два сервера");
    let mut endpoints = [
        Endpoint::new(&stack.hosts, Role::A),
        Endpoint::new(&stack.hosts, Role::B),
    ];
    let mut field = Field::Address(0);
    let mut error = String::new();
    loop {
        let mut fields = Vec::new();
        for (i, e) in endpoints.iter().enumerate() {
            fields.push((Field::Address(i), format!("{}  {}", role(i, l), e.address)));
            fields.push((
                Field::Ssh(i),
                format!("  {} · SSH", if e.expanded { "−" } else { "+" }),
            ));
            if e.expanded {
                fields.push((
                    Field::Login(i),
                    format!("  {}  {}", l.pick("Login", "Логин"), e.login),
                ));
                fields.push((
                    Field::Port(i),
                    format!("  {}  {}", l.pick("Port", "Порт"), e.port),
                ));
            }
        }
        fields.push((
            Field::Review,
            l.pick("Check addresses and review", "Проверить адреса")
                .into(),
        ));
        fields.push((Field::Back, l.pick("Back", "Назад").into()));
        let index = fields
            .iter()
            .position(|(f, _)| *f == field)
            .unwrap_or_default();
        let labels: Vec<_> = fields.iter().map(|(_, label)| label.as_str()).collect();
        let index = ui::select(l, title, &error, &labels, index, None)?;
        field = fields[index].0;
        match field {
            Field::Back => return Ok(None),
            Field::Review => {}
            Field::Ssh(i) => {
                endpoints[i].expanded = !endpoints[i].expanded;
                continue;
            }
            Field::Address(i) | Field::Port(i) | Field::Login(i) => {
                let (value, label) = match field {
                    Field::Address(_) => (&mut endpoints[i].address, role(i, l)),
                    Field::Login(_) => (&mut endpoints[i].login, l.pick("SSH login", "Логин SSH")),
                    _ => (&mut endpoints[i].port, l.pick("SSH port", "Порт SSH")),
                };
                match ui::edit(l, label, value) {
                    Ok(v) => {
                        if let Some((login, address)) =
                            v.split_once('@').filter(|_| field == Field::Address(i))
                        {
                            endpoints[i].address = address.to_owned();
                            endpoints[i].login = login.to_owned();
                        } else {
                            *value = v;
                        }
                        error.clear();
                    }
                    Err(e) if e.is::<Back>() => {}
                    Err(e) => return Err(e),
                }
                continue;
            }
        }
        let mut candidate = Stack {
            store: stack.store.clone(),
            hosts: stack.hosts.clone(),
            batch: stack.batch,
        };
        let mut valid = true;
        for (i, endpoint) in endpoints.iter_mut().enumerate() {
            match endpoint.value(i, l) {
                Ok((host, port)) => {
                    if i == 0 {
                        candidate.hosts.a = host;
                        candidate.hosts.a_port = port;
                    } else {
                        candidate.hosts.b = host;
                        candidate.hosts.b_port = port;
                    }
                }
                Err((invalid, message)) => {
                    error = format!("{} · {message}", role(i, l));
                    endpoint.expanded = true;
                    field = invalid;
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        candidate.hosts.interactive_login = true;
        if !candidate.hosts.same_endpoints(&stack.hosts) {
            candidate.hosts.profile_store = None;
        }
        if let Err(e) = candidate.hosts.validate() {
            error = format!("{e:#}");
            continue;
        }
        let mut connecting = None;
        println!("{}", l.pick(
            "At a sudo password prompt, Ctrl+D on an empty line returns to setup.",
            "Чтобы вернуться к настройке из запроса пароля sudo, нажмите Ctrl+D в пустой строке."
        ));
        let preflight = progress::run(l, |report| {
            candidate.plan_with(&args.sni, &mut |event| {
                connecting = match &event {
                    InstallEvent::Connecting(r) => Some(*r),
                    _ => None,
                };
                report(event)
            })
        });
        let (session, plan) = match preflight {
            Ok(p) => p,
            Err(e) => {
                error = if vpn_platform::ssh::prompt_cancelled(&e) {
                    l.pick("Authentication cancelled", "Ввод пароля отменён")
                        .into()
                } else {
                    format!("{e:#}")
                };
                if let Some(r) = connecting {
                    let i = usize::from(r == Role::B);
                    error = format!("{} · {error}", role(i, l));
                    field = Field::Address(i);
                }
                continue;
            }
        };
        let mut ports = false;
        let mut review_focus = 0;
        let accepted = loop {
            let endpoint = |role| {
                let (host, port) = candidate.hosts.endpoint(role);
                match port {
                    Some(port) => format!("{role} · {host} · SSH {port}"),
                    None => format!("{role} · {host}"),
                }
            };
            let mut body = format!("{}\n{}", endpoint(Role::A), endpoint(Role::B));
            if ports {
                body.push_str(&format!("\nA  {}  TCP {} / UDP {}\nA → B  TCP {} / UDP {}\nB  {}  TCP {} / UDP {}\nIPv6  {} ↔ {}  UDP {}",
                        plan.a.v4, plan.a.tcp, plan.a.udp, plan.relay_tcp, plan.relay_udp, plan.b.v4,
                        plan.b.tcp, plan.b.udp, plan.a.v6, plan.b.v6, plan.transit));
            }
            let actions = [
                l.pick("Start installation", "Начать установку"),
                l.pick("Port details", "Порты"),
                l.pick("Edit addresses", "Исправить адреса"),
            ];
            match ui::select(l, title, &body, &actions, review_focus, None) {
                Ok(0) => break true,
                Ok(1) => {
                    ports = !ports;
                    review_focus = 1;
                }
                Ok(_) => break false,
                Err(e) if e.is::<Back>() => break false,
                Err(e) => return Err(e),
            }
        };
        if !accepted {
            error.clear();
            continue;
        }
        let mut verified = false;
        let result = progress::run(l, |report| {
            candidate.install_with(
                session,
                args.image.as_deref(),
                args.image_sha256.as_deref(),
                &plan,
                &mut |event| {
                    if matches!(event, InstallEvent::LinkReady) {
                        verified = true;
                    }
                    report(event)
                },
            )
        });
        match result {
            Ok(_) => {
                stack.hosts = candidate.hosts;
                return Ok(Some(verified));
            }
            Err(e) => {
                error = format!(
                    "{} · {e:#}",
                    l.pick("Installation interrupted", "Установка прервана")
                );
                stack.hosts = crate::hosts(args, &stack.store)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correct_b_port_without_resetting_either_endpoint() {
        let hosts = Hosts {
            a: "alice@first".into(),
            b: "bob@second".into(),
            a_port: Some(2222),
            ..Hosts::default()
        };
        let a = Endpoint::new(&hosts, Role::A);
        let mut b = Endpoint::new(&hosts, Role::B);
        b.port = "65536".into();
        b.login = "bad@login".into();
        assert_eq!(b.value(1, Language::Ru).unwrap_err().0, Field::Login(1));
        b.login = "bob".into();
        assert_eq!(b.value(1, Language::Ru).unwrap_err().0, Field::Port(1));
        b.port = "2200".into();
        assert_eq!(
            b.value(1, Language::Ru).unwrap(),
            ("bob@second".into(), Some(2200))
        );
        assert_eq!(
            a.value(0, Language::Ru).unwrap(),
            ("alice@first".into(), Some(2222))
        );
    }
}
