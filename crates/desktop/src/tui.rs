mod batch;
mod devices;
mod handshake;
pub(crate) mod health;
mod input;
mod profiles;
mod setup;
use super::{ask, backup_action, routes, Args};
use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use input::{field, Back};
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
use vpn_domain::{Group, Language, Role};

const ITEMS: &[(&str, &str, &str, &str)] = &[
    (
        "Set up two servers",
        "Настроить два сервера",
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
        "Check VPN",
        "Проверить VPN",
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
        "Servers",
        "Серверы",
        "View SSH addresses, change the profile group or run setup again.",
        "Посмотрите адреса SSH, смените группу или повторите установку.",
    ),
    (
        "Encrypted backup",
        "Резервная копия",
        "Save or restore private controller files in an encrypted archive.",
        "Сохраните файлы приложения в зашифрованный архив или восстановите их.",
    ),
    (
        "Restore a backup",
        "Восстановить копию",
        "Use an encrypted backup to manage an existing VPN.",
        "Откройте зашифрованный архив, чтобы управлять уже настроенным VPN.",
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
    let visible: &[usize] = if known {
        &[1, 3, 4, 2, 5, 7, 6]
    } else {
        &[0, 8]
    };
    *index = (*index).min(visible.len() - 1);
    let status = if known {
        l.pick("Server settings saved", "Настройки серверов сохранены")
    } else {
        l.pick(
            "Set up two servers or restore a backup",
            "Настройте два сервера или восстановите копию",
        )
    };
    if !io::stdout().is_terminal() {
        println!("{status}");
        for (i, &item) in visible.iter().enumerate() {
            let (en, ru, ..) = ITEMS[item];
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
    enable_raw_mode()?;
    let _screen = Screen;
    execute!(io::stdout(), EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let teal = Color::Rgb(89, 214, 190);
    let grey = Color::Rgb(150, 166, 185);
    loop {
        terminal.draw(|f| {
            let wide = f.area().width.saturating_sub(2) >= 72;
            let rows = Layout::vertical([
                Constraint::Length(3),
                Constraint::Min(4),
                Constraint::Length(if wide { 0 } else { 2 }),
                Constraint::Length(2),
            ])
            .margin(1)
            .split(f.area());
            let group = match group {
                Group::Direct => l.pick("VPN on A (Russia)", "VPN на A (Россия)"),
                Group::Original => l.pick("VPN on B via A", "VPN на B через A"),
            };
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(vec![
                        Span::styled(
                            "VPN Access",
                            Style::default().fg(teal).add_modifier(Modifier::BOLD),
                        ),
                        Span::raw("   "),
                        Span::styled(if known { group } else { "" }, Style::default().fg(grey)),
                    ]),
                    Line::from(status),
                ])
                .wrap(Wrap { trim: true }),
                rows[0],
            );
            let panes = Layout::horizontal([
                Constraint::Percentage(if wide { 49 } else { 100 }),
                Constraint::Min(0),
            ])
            .split(rows[1]);
            let items: Vec<_> = visible
                .iter()
                .enumerate()
                .map(|(i, &item)| {
                    let (en, ru, ..) = ITEMS[item];
                    ListItem::new(format!(" {}  {}", i + 1, l.pick(en, ru)))
                })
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
            let descr = ITEMS[visible[*index]];
            if wide {
                let panel = block(l.pick(" Details ", " Подробности "));
                let inner = panel.inner(panes[1]);
                f.render_widget(panel, panes[1]);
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
                    ])
                    .wrap(Wrap { trim: false }),
                    area,
                );
            } else {
                f.render_widget(
                    Paragraph::new(l.pick(descr.2, descr.3)).wrap(Wrap { trim: true }),
                    rows[2],
                );
            }
            f.render_widget(
                Paragraph::new(l.pick(
                    "↑ ↓  Move    Enter  Open    L  Русский    Q  Quit",
                    "↑ ↓  Выбор    Enter  Открыть    L  English    Q  Выход",
                ))
                .style(Style::default().fg(grey))
                .wrap(Wrap { trim: true }),
                rows[3],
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
                    *index = (*index + 1) % visible.len()
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *index = (*index + visible.len() - 1) % visible.len()
                }
                KeyCode::Char(c @ '1'..='8') if (c as usize - '1' as usize) < visible.len() => {
                    *index = c as usize - '1' as usize;
                    return Ok(Choice::Item(visible[*index]));
                }
                KeyCode::Enter => return Ok(Choice::Item(visible[*index])),
                _ => {}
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
    let mut index = 0;
    loop {
        let known =
            stack.hosts.validate().is_ok() && stack.root().join("deployment.json").is_file();
        let group = stack.group()?;
        match menu(l, &mut index, group, known)? {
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
                if !known && completed {
                    index = 0;
                }
                l = stack.store.language();
                if !completed || matches!(i, 5 | 7 | 8) {
                    ask(l.pick("Press Enter to continue.", "Нажмите Enter для возврата."))?;
                }
            }
        }
    }
}
