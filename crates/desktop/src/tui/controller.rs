use super::input::Back;
use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
    Frame, Terminal,
};
use std::io::{self, IsTerminal};
use vpn_domain::Language;

pub(super) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    }
}

// Release the terminal before executing the selected action. In particular,
// OpenSSH, sudo and backup password prompts must own a cooked terminal.
fn screen<T>(
    mut draw: impl FnMut(&mut Frame, &T),
    mut state: T,
    mut key: impl FnMut(&mut T, KeyCode) -> Result<bool>,
) -> Result<T> {
    enable_raw_mode()?;
    let _guard = Screen;
    execute!(io::stdout(), EnterAlternateScreen)?;
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    loop {
        term.draw(|f| draw(f, &state))?;
        if let Event::Key(KeyEvent {
            code,
            kind,
            modifiers,
            ..
        }) = event::read()?
        {
            if kind == KeyEventKind::Release {
                continue;
            }
            if code == KeyCode::Esc
                || (code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL))
            {
                return Err(Back.into());
            }
            let code = if code == KeyCode::Char('u') && modifiers.contains(KeyModifiers::CONTROL) {
                KeyCode::Char('\u{15}')
            } else if modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char(_))
            {
                continue;
            } else {
                code
            };
            if key(&mut state, code)? {
                return Ok(state);
            }
        }
    }
}

fn accent() -> Style {
    Style::default()
        .fg(Color::Rgb(110, 225, 199))
        .add_modifier(Modifier::BOLD)
}

struct Selection {
    index: usize,
    scroll: u16,
}

fn select_key(state: &mut Selection, code: KeyCode, len: usize) -> bool {
    match code {
        KeyCode::Down | KeyCode::Tab => state.index = (state.index + 1) % len,
        KeyCode::Up | KeyCode::BackTab => state.index = (state.index + len - 1) % len,
        KeyCode::Home => state.index = 0,
        KeyCode::End => state.index = len - 1,
        KeyCode::PageDown => state.scroll = state.scroll.saturating_add(3),
        KeyCode::PageUp => state.scroll = state.scroll.saturating_sub(3),
        KeyCode::Enter => return true,
        _ => {}
    }
    false
}

fn block(title: &str) -> Block<'_> {
    Block::default().borders(Borders::ALL).title(title)
}

struct Choices<'a, S> {
    language: Language,
    title: &'a str,
    body: &'a str,
    actions: &'a [S],
    side: Option<&'a str>,
}
impl<S: AsRef<str>> Choices<'_, S> {
    fn draw(&self, f: &mut Frame, state: &Selection) {
        let l = self.language;
        let title = self.title;
        let body = self.body;
        let actions = self.actions;
        let side = self.side;
        let area = f.area();
        f.render_widget(
            Block::default().style(
                Style::default()
                    .bg(Color::Rgb(20, 25, 32))
                    .fg(Color::Rgb(220, 228, 237)),
            ),
            area,
        );
        let body_width = usize::from(area.width.saturating_sub(2).max(1));
        let body_lines: usize = body
            .lines()
            .map(|line| line.chars().count().max(1).div_ceil(body_width))
            .sum();
        let body_height = (body_lines.min(usize::from(area.height / 2)) as u16)
            .min(area.height.saturating_sub(6));
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(body_height),
            Constraint::Min(2),
            Constraint::Length(2),
        ])
        .margin(1)
        .split(area);
        f.render_widget(Paragraph::new(title).style(accent()), rows[0]);
        f.render_widget(
            Paragraph::new(body)
                .wrap(Wrap { trim: false })
                .scroll((state.scroll, 0)),
            rows[1],
        );
        let mut menu = rows[2];
        if let Some(names) = side.filter(|_| area.width >= 76) {
            let panes =
                Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                    .split(rows[2]);
            menu = panes[1];
            let sidebar = Paragraph::new(names)
                .block(block(l.pick("Devices", "Устройства")))
                .wrap(Wrap { trim: false })
                .scroll((state.scroll, 0));
            f.render_widget(sidebar, panes[0]);
        }
        let items: Vec<_> = actions.iter().map(|s| ListItem::new(s.as_ref())).collect();
        let mut selection = ListState::default().with_selected(Some(state.index));
        f.render_stateful_widget(
            List::new(items)
                .block(block(l.pick("Choose", "Выбор")))
                .highlight_symbol("› ")
                .highlight_style(
                    Style::default()
                        .bg(Color::Rgb(42, 73, 84))
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            menu,
            &mut selection,
        );
        f.render_widget(
            Paragraph::new(l.pick(
                "↑ ↓  Move   Enter  Select   Esc  Back   PgUp/PgDn  Read",
                "↑ ↓  Выбор   Enter  Открыть   Esc  Назад   PgUp/PgDn  Текст",
            ))
            .wrap(Wrap { trim: true }),
            rows[3],
        );
    }
}

pub(super) fn select<S: AsRef<str>>(
    l: Language,
    title: &str,
    body: &str,
    actions: &[S],
    index: usize,
    side: Option<&str>,
) -> Result<usize> {
    assert!(!actions.is_empty());
    let state = Selection {
        index: index.min(actions.len() - 1),
        scroll: 0,
    };
    let page = Choices {
        language: l,
        title,
        body,
        actions,
        side,
    };
    let selected = screen(
        |f, state| page.draw(f, state),
        state,
        |s, k| {
            if page.side.is_some() && matches!(k, KeyCode::Tab | KeyCode::BackTab | KeyCode::Left) {
                return Err(Back.into());
            }
            Ok(select_key(s, k, actions.len()))
        },
    )?;
    Ok(selected.index)
}

pub(super) fn menu(l: Language, title: &str, body: &str, actions: &[&str]) -> Result<usize> {
    select(l, title, body, actions, 0, None)
}

pub(super) fn notice(l: Language, title: &str, body: &str) -> Result<()> {
    match menu(l, title, body, &[l.pick("Back", "Назад")]) {
        Err(e) if e.is::<Back>() => Ok(()),
        result => result.map(|_| ()),
    }
}

// Keep the cursor at a Unicode scalar boundary when editing names or paths.
pub(super) fn edit(l: Language, title: &str, value: &str) -> Result<String> {
    let chars: Vec<char> = value.chars().collect();
    let cursor = chars.len();
    let (chars, _) = screen(
        |f, state: &(Vec<char>, usize)| {
            let rows = Layout::vertical([
                Constraint::Length(2),
                Constraint::Length(3),
                Constraint::Min(1),
            ])
            .margin(1)
            .split(f.area());
            f.render_widget(Paragraph::new(title).style(accent()), rows[0]);
            let width = usize::from(rows[1].width.saturating_sub(3));
            let mut start = state.1.saturating_sub(width);
            let mut cursor_col =
                Line::raw(state.0[start..state.1].iter().collect::<String>()).width();
            while cursor_col > width && start < state.1 {
                cursor_col =
                    cursor_col.saturating_sub(Line::raw(state.0[start].to_string()).width());
                start += 1;
            }
            let visible: String = state.0.iter().skip(start).collect();
            f.render_widget(
                Paragraph::new(visible).block(Block::default().borders(Borders::ALL)),
                rows[1],
            );
            let Rect { x, y, .. } = rows[1];
            f.set_cursor_position((x.saturating_add(1 + cursor_col as u16), y.saturating_add(1)));
            f.render_widget(
                Paragraph::new(l.pick(
                    "Enter  Accept   Esc  Cancel   Ctrl+U  Clear",
                    "Enter  Принять   Esc  Отмена   Ctrl+U  Очистить",
                )),
                rows[2],
            );
        },
        (chars, cursor),
        |(text, at), k| {
            match k {
                KeyCode::Char('\u{15}') => {
                    text.clear();
                    *at = 0;
                }
                KeyCode::Char(c) if !c.is_control() => {
                    text.insert(*at, c);
                    *at += 1;
                }
                KeyCode::Backspace if *at > 0 => {
                    *at -= 1;
                    text.remove(*at);
                }
                KeyCode::Delete if *at < text.len() => {
                    text.remove(*at);
                }
                KeyCode::Left => *at = at.saturating_sub(1),
                KeyCode::Right => *at = (*at + 1).min(text.len()),
                KeyCode::Home => *at = 0,
                KeyCode::End => *at = text.len(),
                KeyCode::Enter => return Ok(true),
                _ => {}
            }
            Ok(false)
        },
    )?;
    Ok(chars.into_iter().collect::<String>().trim().to_owned())
}

#[derive(Default, Clone, Copy)]
pub(super) struct HomeFocus {
    pub row: usize,
    pub command: usize,
    pub commands: bool,
}

impl HomeFocus {
    fn key(&mut self, code: KeyCode, rows: usize, commands: usize) -> bool {
        if matches!(code, KeyCode::Tab | KeyCode::BackTab) {
            self.commands = rows == 0 || !self.commands;
            return false;
        }
        let (index, len) = if self.commands {
            (&mut self.command, commands)
        } else {
            (&mut self.row, rows)
        };
        match code {
            KeyCode::Enter => return true,
            KeyCode::Left | KeyCode::Up => *index = (*index + len - 1) % len,
            KeyCode::Down | KeyCode::Right => *index = (*index + 1) % len,
            KeyCode::Home => *index = 0,
            KeyCode::End => *index = len - 1,
            _ => {}
        }
        false
    }
}

pub(super) struct DeviceList<'a> {
    pub names: &'a [String],
    pub previews: &'a [String],
    pub commands: &'a [&'a str],
    pub status: &'a str,
}

impl DeviceList<'_> {
    fn draw(&self, f: &mut Frame, l: Language, focus: &HomeFocus) {
        use ratatui::text::Span;
        let area = f.area();
        let wide = area.width >= 76;
        let active = Style::default()
            .bg(Color::Rgb(42, 73, 84))
            .fg(Color::White)
            .add_modifier(Modifier::BOLD);
        let mut lines = vec![];
        let mut spans = Vec::new();
        let mut columns = 0;
        for (i, label) in self.commands.iter().enumerate() {
            let selected = focus.commands && focus.command == i;
            let text = if selected {
                format!("[› {label}] ")
            } else {
                format!("[{label}] ")
            };
            let width = Line::raw(text.as_str()).width();
            if columns > 0 && columns + width > area.width.saturating_sub(2) as usize {
                lines.push(Line::from(std::mem::take(&mut spans)));
                columns = 0;
            }
            let style = if selected { active } else { Style::default() };
            spans.push(Span::styled(text, style));
            columns += width;
        }
        lines.push(Line::from(spans));
        if lines.len() as u16 + 9 > area.height {
            let style = if focus.commands {
                active
            } else {
                Style::default()
            };
            lines = vec![Line::styled(
                format!("‹ {} ›", self.commands[focus.command]),
                style,
            )];
        }
        f.render_widget(
            Block::default().style(
                Style::default()
                    .bg(Color::Rgb(20, 25, 32))
                    .fg(Color::Rgb(220, 228, 237)),
            ),
            area,
        );
        let regions = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length((self.status.lines().count() as u16).min(4)),
            Constraint::Length(lines.len() as u16),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .margin(1)
        .split(area);
        f.render_widget(
            Paragraph::new(l.pick("VPN Access · Devices", "VPN Access · Устройства"))
                .style(accent()),
            regions[0],
        );
        f.render_widget(
            Paragraph::new(self.status).wrap(Wrap { trim: false }),
            regions[1],
        );
        f.render_widget(Paragraph::new(lines), regions[2]);
        let mut list = regions[3];
        if wide {
            let panes =
                Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                    .split(list);
            list = panes[0];
            let detail = self
                .previews
                .get(focus.row)
                .map(String::as_str)
                .unwrap_or("");
            f.render_widget(
                Paragraph::new(detail)
                    .block(block(l.pick("Details", "Подробности")))
                    .wrap(Wrap { trim: false }),
                panes[1],
            );
        }
        let items: Vec<_> = self
            .names
            .iter()
            .map(|n| ListItem::new(n.as_str()))
            .collect();
        let mut selection =
            ListState::default().with_selected((!items.is_empty()).then_some(focus.row));
        f.render_stateful_widget(
            List::new(items)
                .block(block(l.pick("Devices", "Устройства")))
                .highlight_symbol("› ")
                .highlight_style(if focus.commands {
                    Style::default()
                } else {
                    active
                }),
            list,
            &mut selection,
        );
        f.render_widget(
            Paragraph::new(l.pick(
                "Tab  Devices / actions   Arrows  Move   Enter  Open",
                "Tab  Устройства / действия   Стрелки  Выбор   Enter  Открыть",
            ))
            .wrap(Wrap { trim: true }),
            regions[4],
        );
    }

    pub fn choose(&self, l: Language, mut focus: HomeFocus) -> Result<HomeFocus> {
        focus.row = focus.row.min(self.names.len().saturating_sub(1));
        focus.commands |= self.names.is_empty();
        screen(
            |f, s| self.draw(f, l, s),
            focus,
            |s, k| Ok(s.key(k, self.names.len(), self.commands.len())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn selection_survives_actions_and_terminal_resize() {
        let names = ["Tablet".to_owned(), "Phone".to_owned()];
        let previews = ["Tablet profile".to_owned(), "Phone profile".to_owned()];
        let commands = ["Add", "Check tunnel"];
        let page = DeviceList {
            names: &names,
            previews: &previews,
            commands: &commands,
            status: "Unchecked",
        };
        let mut focus = HomeFocus::default();
        assert!(!focus.key(KeyCode::Down, names.len(), commands.len()));
        for width in [96, 42, 96] {
            let mut term = Terminal::new(TestBackend::new(width, 20)).unwrap();
            term.draw(|frame| page.draw(frame, Language::En, &focus))
                .unwrap();
            let lines = term
                .backend()
                .buffer()
                .content
                .chunks(width as usize)
                .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(lines.contains("› Phone"));
            assert_eq!(lines.contains("Phone profile"), width >= 76);
            assert!(focus.key(KeyCode::Enter, names.len(), commands.len()));
            focus.key(KeyCode::Tab, names.len(), commands.len());
            assert!(focus.commands);
            focus.key(KeyCode::BackTab, names.len(), commands.len());
            assert_eq!(focus.row, 1);
            assert!(!focus.commands);
        }
    }
}
