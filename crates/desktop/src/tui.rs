use super::{ask, backup_action, confirm, describe, paths, route, Args};
use anyhow::{ensure, Context, Result};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
    Terminal,
};
use std::{
    io::{self, IsTerminal},
    path::Path,
};
use vpn_application::Stack;
use vpn_domain::{numbered_names, DeviceName, Group, Hosts, Language, Role};
use vpn_platform::store::Store;

const ITEMS: &[(&str, &str, &str, &str)] = &[
    (
        "Set up servers",
        "Настроить серверы",
        "Connect two VPS, review their ports and start Docker services.",
        "Введите адреса двух VPS, проверьте порты и запустите контейнеры.",
    ),
    (
        "Add a device",
        "Добавить устройство",
        "Create a personal AmneziaVPN file for a phone or computer.",
        "Создайте личный файл AmneziaVPN для телефона или компьютера.",
    ),
    (
        "Add a batch",
        "Добавить несколько",
        "Choose a name and number of devices. Each receives its own key.",
        "Задайте общее имя и число устройств. У каждого будет свой ключ.",
    ),
    (
        "Devices",
        "Устройства",
        "See connections, share a QR code or revoke one device.",
        "Посмотрите подключения, получите QR-код или отзовите доступ.",
    ),
    (
        "Check connection",
        "Проверить соединение",
        "Check both gateway containers and the IPv6 handshake between them.",
        "Проверьте контейнеры и время последнего соединения A и B по IPv6.",
    ),
    (
        "Look up a website",
        "Проверить сайт",
        "See which server handles each IP address of a website.",
        "Узнайте, через какой сервер пойдёт трафик к каждому IP сайта.",
    ),
    (
        "Profile group",
        "Группа профилей",
        "Choose where new profiles connect and decrypt their traffic.",
        "Выберите, на каком сервере завершается VPN для новых устройств.",
    ),
    (
        "Encrypted backup",
        "Резервная копия",
        "Save or restore private controller files in an encrypted archive.",
        "Сохраните файлы приложения в зашифрованный архив или восстановите их.",
    ),
];
struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    }
}
enum Choice {
    Item(usize),
    Language,
    Quit,
}
fn menu(l: Language, index: &mut usize, group: Group, known: bool) -> Result<Choice> {
    if !io::stdout().is_terminal() {
        for (i, (en, ru, ..)) in ITEMS.iter().enumerate() {
            println!("{}  {}", i + 1, l.pick(en, ru));
        }
        let v = ask(l.pick("1–8 · L language · Q quit", "1–8 · L язык · Q выход"))?;
        return Ok(match v.to_lowercase().as_str() {
            "l" => Choice::Language,
            "q" | "" => Choice::Quit,
            n => Choice::Item(
                n.parse::<usize>()?
                    .checked_sub(1)
                    .filter(|i| *i < ITEMS.len())
                    .context("Choose 1–8")?,
            ),
        });
    }
    enable_raw_mode()?;
    let _screen = Screen;
    execute!(io::stdout(), EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let teal = Color::Rgb(89, 214, 190);
    let grey = Color::Rgb(150, 166, 185);
    loop {
        terminal.draw(|f| {
            let rows = Layout::vertical([
                Constraint::Length(3),
                Constraint::Min(4),
                Constraint::Length(2),
            ])
            .margin(1)
            .split(f.area());
            let group = match group {
                Group::Direct => l.pick("Direct entry", "Прямой вход"),
                Group::Original => l.pick("Original entry", "Исходный вход"),
            };
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(vec![
                        Span::styled(
                            "VPN Access",
                            Style::default().fg(teal).add_modifier(Modifier::BOLD),
                        ),
                        Span::raw("   "),
                        Span::styled(group, Style::default().fg(grey)),
                    ]),
                    Line::from(l.pick(
                        "Server and device management",
                        "Управление серверами и устройствами",
                    )),
                ]),
                rows[0],
            );
            let wide = rows[1].width >= 72;
            let panes = Layout::horizontal([
                Constraint::Percentage(if wide { 49 } else { 100 }),
                Constraint::Min(0),
            ])
            .split(rows[1]);
            let items: Vec<_> = ITEMS
                .iter()
                .enumerate()
                .map(|(i, (en, ru, ..))| ListItem::new(format!(" {}  {}", i + 1, l.pick(en, ru))))
                .collect();
            let mut state = ListState::default().with_selected(Some(*index));
            let block = |title: &'static str| {
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .title(title)
                    .border_style(Style::default().fg(grey))
            };
            f.render_stateful_widget(
                List::new(items)
                    .block(block(l.pick(" Actions ", " Действия ")))
                    .highlight_style(
                        Style::default()
                            .bg(Color::Rgb(32, 71, 81))
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    )
                    .highlight_symbol("›"),
                panes[0],
                &mut state,
            );
            if wide {
                let descr = ITEMS[*index];
                let panel = block(l.pick(" Details ", " Подробности "));
                let inner = panel.inner(panes[1]);
                f.render_widget(panel, panes[1]);
                let status = if known {
                    l.pick("A and B configured", "Адреса A и B сохранены")
                } else {
                    l.pick("Start with Set up servers", "Начните с настройки серверов")
                };
                let area = Rect::new(
                    inner.x + 1,
                    inner.y + 1,
                    inner.width.saturating_sub(2),
                    inner.height.saturating_sub(1),
                );
                f.render_widget(
                    Paragraph::new(vec![
                        Line::styled(
                            l.pick(descr.0, descr.1),
                            Style::default().fg(teal).add_modifier(Modifier::BOLD),
                        ),
                        Line::raw(""),
                        Line::raw(l.pick(descr.2, descr.3)),
                        Line::raw(""),
                        Line::styled(status, Style::default().fg(grey)),
                    ])
                    .wrap(Wrap { trim: false }),
                    area,
                );
            }
            f.render_widget(
                Paragraph::new(l.pick(
                    "↑ ↓  Move    Enter  Open    L  Русский    Q  Quit",
                    "↑ ↓  Выбор    Enter  Открыть    L  English    Q  Выход",
                ))
                .style(Style::default().fg(grey))
                .wrap(Wrap { trim: true }),
                rows[2],
            );
        })?;
        if let Event::Key(k) = event::read()? {
            if k.kind == KeyEventKind::Release {
                continue;
            }
            match k.code {
                KeyCode::Esc | KeyCode::Char('q' | 'Q') => return Ok(Choice::Quit),
                KeyCode::Char('l' | 'L') => return Ok(Choice::Language),
                KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                    *index = (*index + 1) % ITEMS.len()
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *index = (*index + ITEMS.len() - 1) % ITEMS.len()
                }
                KeyCode::Char(c @ '1'..='8') => {
                    *index = c as usize - '1' as usize;
                    return Ok(Choice::Item(*index));
                }
                KeyCode::Enter => return Ok(Choice::Item(*index)),
                _ => {}
            }
        }
    }
}
fn with_default(label: &str, default: &str) -> Result<String> {
    let input = ask(&format!("{label} [{default}]"))?;
    Ok(if input.is_empty() {
        default.into()
    } else {
        input
    })
}
fn server(role: Role, previous: &Hosts, l: Language) -> Result<(String, Option<u16>)> {
    let (old, port) = previous.endpoint(role);
    let (login, addr) = old.rsplit_once('@').unwrap_or(("root", old));
    let host = with_default(
        &format!(
            "{} {role} · {}",
            l.pick("Server", "Сервер"),
            l.pick("IP or SSH alias", "IP или псевдоним SSH")
        ),
        addr,
    )?;
    ensure!(!host.is_empty(), "Enter the server address");
    let user = with_default(
        l.pick("Login", "Логин"),
        if old.is_empty() || old.contains('@') {
            login
        } else {
            ""
        },
    )?;
    let port_text = with_default(
        l.pick(
            "SSH port (blank uses your SSH settings)",
            "Порт SSH (пусто — из настроек SSH)",
        ),
        &port.map(|p| p.to_string()).unwrap_or_default(),
    )?;
    let port = if port_text.is_empty() {
        None
    } else {
        Some(port_text.parse()?)
    };
    Ok((
        if user.is_empty() {
            host
        } else {
            format!("{user}@{host}")
        },
        port,
    ))
}
fn setup(stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
    println!(
        "{}",
        l.pick(
            "Enter SSH access for each server. OpenSSH asks for passwords locally.",
            "Введите данные SSH каждого сервера. Пароли запросит OpenSSH на этом компьютере."
        )
    );
    let (a, a_port) = server(Role::A, &stack.hosts, l)?;
    let (b, b_port) = server(Role::B, &stack.hosts, l)?;
    let hosts = Hosts {
        a,
        b,
        a_port,
        b_port,
        ssh_config: stack.hosts.ssh_config.clone(),
        interactive_login: true,
    };
    hosts.validate()?;
    let candidate = Stack {
        store: stack.store.clone(),
        hosts,
        batch: stack.batch,
    };
    let (session, p) = candidate.plan(&args.sni)?;
    describe(&p, l);
    confirm(
        false,
        l,
        l.pick("Install with these ports?", "Установить с этими портами?"),
    )?;
    let files = candidate.install(
        session,
        args.image.as_deref(),
        args.image_sha256.as_deref(),
        &p,
    )?;
    paths(&files);
    stack.hosts = candidate.hosts;
    Ok(())
}
fn devices(stack: &Stack, g: Group, l: Language) -> Result<()> {
    let list = stack.devices(g)?;
    for (i, d) in list.iter().enumerate() {
        println!("{}  {}  {}", i + 1, d.name, if d.owner { "★" } else { "" });
    }
    let input = ask(l.pick(
        "Device number (Enter to return)",
        "Номер устройства (Enter для возврата)",
    ))?;
    if input.is_empty() {
        return Ok(());
    }
    let d = input
        .parse::<usize>()?
        .checked_sub(1)
        .and_then(|i| list.get(i))
        .context("Unknown device")?;
    let n = DeviceName::parse(&d.name)?;
    if d.owner {
        println!("{}", stack.area(g).join("profiles").display());
        return Ok(());
    }
    match ask(l.pick(
        "1 · Share QR   2 · Revoke   Enter · Return",
        "1 · QR-код   2 · Отозвать   Enter · Назад",
    ))?
    .as_str()
    {
        "1" => {
            let p = stack.qr(g, &n)?;
            println!("{}", p.display());
            vpn_platform::desktop::open(&p)?;
        }
        "2" => {
            confirm(
                false,
                l,
                &format!("{} {n}?", l.pick("Revoke", "Отозвать доступ для")),
            )?;
            stack.revoke(g, &n, &d.public)?;
        }
        _ => {}
    }
    Ok(())
}
fn item(i: usize, stack: &mut Stack, args: &Args, l: Language, g: Group) -> Result<()> {
    match i {
        0 => setup(stack, args, l)?,
        1 => {
            let n = DeviceName::parse(&ask(l.pick("Device name", "Имя устройства"))?)?;
            paths(&stack.share(g, &[n])?);
        }
        2 => {
            let prefix = ask(l.pick("Name prefix", "Начало имени"))?;
            let count = ask(l.pick("How many devices?", "Сколько устройств?"))?.parse()?;
            paths(&stack.share(g, &numbered_names(&prefix, count, 1)?)?);
        }
        3 => devices(stack, g, l)?,
        4 => {
            for row in stack.check()? {
                println!("{} · {} · IPv6 ✓", row["role"], row["version"]);
            }
        }
        5 => route(stack, g, &ask(l.pick("Website or IP", "Сайт или IP"))?)?,
        6 => {
            let n = ask(l.pick(
                "1 · Direct (RU exits A immediately)   2 · Original (VPN ends on B)",
                "1 · Прямой (РФ сразу через A)   2 · Исходный (VPN завершается на B)",
            ))?;
            match n.as_str() {
                "1" => stack.select(Group::Direct)?,
                "2" => stack.select(Group::Original)?,
                _ => {}
            }
        }
        7 => {
            let choice = ask(l.pick(
                "1 · Export   2 · Restore",
                "1 · Сохранить   2 · Восстановить",
            ))?;
            if choice == "1" || choice == "2" {
                let path = ask(l.pick("Archive path", "Путь к архиву"))?;
                backup_action(&stack.store, Path::new(&path), choice == "1", l)?;
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}
pub fn run(original: &Stack, args: &Args, mut l: Language) -> Result<()> {
    let mut stack = Stack {
        store: Store::new(original.store.root().to_owned()),
        hosts: original.hosts.clone(),
        batch: original.batch,
    };
    let mut index = 0;
    loop {
        let group = stack.group()?;
        match menu(l, &mut index, group, stack.hosts.validate().is_ok())? {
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
                if let Err(e) = item(i, &mut stack, args, l, group) {
                    eprintln!("{e:#}");
                }
                ask(l.pick("Press Enter to continue.", "Нажмите Enter для возврата."))?;
            }
        }
    }
}
