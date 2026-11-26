use anyhow::Result;
use std::{
    io::{self, IsTerminal, Write},
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};
use vpn_application::InstallEvent;
use vpn_domain::Language;

fn message(event: &InstallEvent, l: Language, columns: usize) -> String {
    use InstallEvent::*;
    let server = l.pick("Server", "Сервер");
    match event {
        Connecting(r) => format!(
            "{server} {r} · {}",
            l.pick("Connecting via SSH", "Подключение по SSH")
        ),
        Inspecting => l
            .pick(
                "Checking server addresses and ports",
                "Проверяем адреса и порты серверов",
            )
            .into(),
        VerifyingImage => l
            .pick("Verifying the local image", "Проверяем локальный образ")
            .into(),
        Docker(r) => format!(
            "{server} {r} · {}",
            l.pick("Preparing Docker", "Подготовка Docker")
        ),
        Upload { role, sent, total } => {
            let percent = (sent * 100).checked_div(*total).unwrap_or(0);
            let (scale, unit) = if *total >= 1 << 20 {
                (1048576., l.pick("MiB", "МиБ"))
            } else {
                (1., l.pick("B", "Б"))
            };
            let size = format!(
                "{:.1}/{:.1} {unit}",
                *sent as f64 / scale,
                *total as f64 / scale
            );
            let label = if columns < 64 {
                format!("{role} · {}", l.pick("Upload", "Передача"))
            } else {
                format!(
                    "{server} {role} · {}",
                    l.pick("Sending image", "Передача образа")
                )
            };
            let cells = columns
                .saturating_sub(label.chars().count() + size.chars().count() + 11)
                .min(20);
            if cells < 3 {
                return format!("{label} · {percent}% · {size}");
            }
            let filled = percent as usize * cells / 100;
            format!(
                "{label} [{}{}] {size} · {percent}%",
                "=".repeat(filled),
                " ".repeat(cells - filled)
            )
        }
        LoadingImage(r) => format!(
            "{server} {r} · {}",
            l.pick("Loading image in Docker", "Загрузка образа в Docker")
        ),
        Configuring(r) => format!(
            "{server} {r} · {}",
            l.pick("Configuring services", "Настройка сервисов")
        ),
        Linking => l
            .pick("Configuring the tunnel A ↔ B", "Настройка туннеля A ↔ B")
            .into(),
        Validating(r) => format!(
            "{server} {r} · {}",
            l.pick("Validating configuration", "Проверка конфигурации")
        ),
        Starting(r) => format!(
            "{server} {r} · {}",
            l.pick("Starting services", "Запуск сервисов")
        ),
        Profiles => l
            .pick("Preparing owner profiles", "Подготовка профилей владельца")
            .into(),
        CheckingLink => l
            .pick(
                "Waiting for an IPv6 handshake A ↔ B",
                "Ожидаем соединение A ↔ B по IPv6",
            )
            .into(),
        LinkReady => l
            .pick(
                "A ↔ B · IPv6 connection verified",
                "A ↔ B · связь по IPv6 проверена",
            )
            .into(),
        LinkPending(reason) => format!(
            "{} · {reason}",
            l.pick(
                "Services installed. Use Check connection to verify the tunnel",
                "Сервисы установлены. Проверьте туннель через «Проверить соединение»"
            )
        ),
    }
}

struct Line {
    event: InstallEvent,
    started: Instant,
    drawn: Instant,
}
impl Line {
    fn draw(&mut self, l: Language) {
        let sec = self.started.elapsed().as_secs();
        let width = crossterm::terminal::size().map_or(80, |(w, _)| usize::from(w));
        let clock = format!(" · {}:{:02}", sec / 60, sec % 60);
        let available = width.saturating_sub(clock.chars().count() + 1);
        let label: String = message(&self.event, l, available)
            .chars()
            .take(available)
            .collect();
        let mut err = io::stderr().lock();
        let _ = write!(err, "\r\x1b[2K{label}{clock}");
        let _ = err.flush();
        self.drawn = Instant::now();
    }
}

pub fn run<T>(
    l: Language,
    work: impl FnOnce(&mut dyn FnMut(InstallEvent)) -> Result<T>,
) -> Result<T> {
    let tty = io::stderr().is_terminal();
    let line = Mutex::new(None::<Line>);
    let (stop, timer) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        if tty {
            let line = &line;
            scope.spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    timer.recv_timeout(Duration::from_millis(500))
                {
                    if let Some(active) = line.lock().unwrap().as_mut() {
                        active.draw(l);
                    }
                }
            });
        }
        let mut last_bucket = None;
        let result = work(&mut |event| {
            if !tty {
                if let InstallEvent::Upload { role, sent, total } = event {
                    let bucket = (role, (sent * 4).checked_div(total).unwrap_or(0));
                    if last_bucket == Some(bucket) {
                        return;
                    }
                    last_bucket = Some(bucket);
                }
                eprintln!("{}", message(&event, l, 100));
                return;
            }
            let mut current = line.lock().unwrap();
            if let Some(active) = current.as_mut() {
                if let (
                    InstallEvent::Upload { role: before, .. },
                    InstallEvent::Upload { role, sent, total },
                ) = (&active.event, &event)
                {
                    if before == role {
                        let redraw =
                            sent == total || active.drawn.elapsed() >= Duration::from_millis(120);
                        active.event = event;
                        if redraw {
                            active.draw(l);
                        }
                        return;
                    }
                }
                eprintln!();
            }
            // OpenSSH and sudo own the terminal while authenticating.
            if matches!(
                event,
                InstallEvent::Connecting(_)
                    | InstallEvent::LinkReady
                    | InstallEvent::LinkPending(_)
            ) {
                *current = None;
                eprintln!("{}", message(&event, l, 100));
            } else {
                let mut next = Line {
                    event,
                    started: Instant::now(),
                    drawn: Instant::now(),
                };
                next.draw(l);
                *current = Some(next);
            }
        });
        drop(stop);
        if line.lock().unwrap().take().is_some() {
            eprintln!();
        }
        result
    })
}
