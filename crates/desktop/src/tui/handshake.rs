use super::profiles::{now, seen};
use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    terminal,
};
use std::{
    io::{self, IsTerminal},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use vpn_application::access::DeviceSession;
use vpn_domain::Language;

struct Raw;
impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}
pub(super) enum Observation {
    Pending,
    Seen(u64),
    Removed,
    Cancelled,
}

impl Observation {
    pub fn message(&self, l: Language) -> String {
        match self {
            Self::Pending | Self::Cancelled => l
                .pick(
                    "Connection not yet confirmed. Check again after connecting.",
                    "Соединение пока не подтверждено. После подключения можно проверить ещё раз.",
                )
                .into(),
            Self::Seen(stamp) => format!(
                "{} · {}",
                l.pick(
                    "Device handshake recorded",
                    "Обмен с устройством зарегистрирован"
                ),
                seen(*stamp, now(), l),
            ),
            Self::Removed => l
                .pick(
                    "Device changed or revoked. Refresh the server list.",
                    "Устройство изменено или отозвано. Обновите список на сервере.",
                )
                .into(),
        }
    }
}
pub(super) fn wait(session: DeviceSession, public: &str, l: Language) -> Result<()> {
    match observe(session, public, l) {
        Ok(observation) => println!("{}", observation.message(l)),
        Err(error) => eprintln!("{error:#}"),
    }
    Ok(())
}
pub(super) fn observe(
    mut session: DeviceSession,
    public: &str,
    l: Language,
) -> Result<Observation> {
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let _raw = if interactive {
        println!(
            "{}",
            l.pick(
                "Waiting up to 30 seconds for the device · Enter or Esc to leave",
                "Ожидаем связь с устройством до 30 секунд · Enter или Esc, чтобы выйти"
            )
        );
        terminal::enable_raw_mode()?;
        Some(Raw)
    } else {
        None
    };
    let interrupt = session.interrupt();
    let deadline = Instant::now() + Duration::from_secs(30);
    let outcome = thread::scope(|scope| -> Result<Observation> {
        let (send, result) = mpsc::channel();
        let (stop, stopping) = mpsc::channel::<()>();
        scope.spawn(move || loop {
            let sample =
                session
                    .devices()
                    .map(|rows| match rows.into_iter().find(|d| d.public == public) {
                        Some(d) if d.seen > 0 => Observation::Seen(d.seen),
                        Some(_) => Observation::Pending,
                        None => Observation::Removed,
                    });
            if !interactive || !matches!(sample, Ok(Observation::Pending)) {
                let _ = send.send(sample);
                break;
            }
            if stopping.recv_timeout(Duration::from_secs(2)) != Err(mpsc::RecvTimeoutError::Timeout)
            {
                break;
            }
        });
        let waiting = (|| loop {
            let tick = Duration::from_millis(150);
            match result.recv_timeout(tick) {
                Ok(sample) => return sample,
                Err(mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!("Device check stopped"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= deadline {
                return Ok(Observation::Pending);
            }
            if interactive && event::poll(Duration::ZERO)? {
                if let Event::Key(key) = event::read()? {
                    if key.kind != KeyEventKind::Release
                        && (matches!(key.code, KeyCode::Enter | KeyCode::Esc)
                            || key.code == KeyCode::Char('c')
                                && key.modifiers.contains(KeyModifiers::CONTROL))
                    {
                        return Ok(Observation::Cancelled);
                    }
                }
            }
        })();
        drop(stop);
        interrupt.stop();
        waiting
    });
    drop(_raw);
    outcome.map_err(|err| {
        err.context(l.pick(
            "Could not check the device",
            "Не удалось проверить устройство",
        ))
    })
}
