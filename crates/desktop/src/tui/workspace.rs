use super::{
    batch, controller as ui,
    guests::{self, Devices},
    health,
    input::{self, Back},
    pair_form, profiles,
};
use crate::{backup_action, routes, Args};
use anyhow::Result;
use std::path::PathBuf;
use vpn_application::{
    health::{Gateway, ServerCheck},
    Stack,
};
use vpn_domain::{Group, Language};
use vpn_platform::backup;

pub(super) fn time(t: u64) -> String {
    format!("{:02}:{:02}:{:02} UTC", t / 3600 % 24, t / 60 % 60, t % 60)
}

#[derive(Default)]
struct Tunnel {
    result: Option<(bool, u64)>,
    last_verified: Option<u64>,
    details: String,
    report: String,
}
impl Tunnel {
    fn record(&mut self, verified: bool, at: u64) {
        self.result = Some((verified, at));
        if verified {
            self.last_verified = Some(at);
        }
    }
    fn summary(&self, l: Language) -> String {
        let Some((verified, at)) = self.result else {
            return l
                .pick("Tunnel A ↔ B · unchecked", "Туннель A ↔ B · не проверен")
                .into();
        };
        let label = if verified {
            l.pick("verified", "связь подтверждена")
        } else {
            l.pick("unconfirmed", "связь не подтверждена")
        };
        let mut text = format!("A ↔ B · {label} · {}", time(at));
        if !verified {
            if let Some(t) = self.last_verified {
                text.push_str(&format!(
                    "\n{} {}",
                    l.pick("Last verified", "Последняя успешная проверка"),
                    time(t)
                ));
            }
        }
        text
    }
    fn check(&mut self, stack: &Stack, l: Language) -> Result<()> {
        println!(
            "{}",
            l.pick("Checking both servers…", "Проверяем оба сервера…")
        );
        match stack.inspect_servers(|_| Ok(())) {
            Ok(checks) => {
                let mut summary = Vec::new();
                health::display(&checks, l, &mut summary)?;
                self.report = String::from_utf8_lossy(&summary).into_owned();
                self.details.clear();
                for check in &checks {
                    match &check.gateway {
                        Gateway::NoSsh(e) | Gateway::NoStatus(e) => {
                            self.details.push_str(&format!("\n{} · {e:#}", check.role))
                        }
                        Gateway::Report(row) => {
                            self.details.push_str(&format!("\n{} · {row}", check.role))
                        }
                    }
                }
                self.record(checks.iter().all(ServerCheck::verified), checks[1].at);
            }
            Err(e) => {
                self.record(false, profiles::now());
                self.report = format!("{e:#}");
                self.details.clear();
            }
        }
        Ok(())
    }
    fn inspect(&mut self, stack: &Stack, l: Language) -> Result<()> {
        self.check(stack, l)?;
        let mut focus = 0;
        loop {
            let body = format!("{}\n\n{}", self.summary(l), self.report);
            let actions = [
                l.pick("Back", "Назад"),
                l.pick("Check again", "Проверить снова"),
                l.pick("Details", "Подробности"),
            ];
            focus = ui::select(
                l,
                l.pick("Check tunnel", "Проверить туннель"),
                &body,
                &actions,
                focus,
                None,
            )?;
            match focus {
                1 => self.check(stack, l)?,
                2 => ui::notice(l, actions[2], &format!("{body}\n{}", self.details))?,
                _ => return Ok(()),
            }
        }
    }
}

fn restore(stack: &mut Stack, args: &Args, l: Language) -> Result<bool> {
    let title = l.pick("Restore a backup", "Восстановить копию");
    let mut folder = stack.store.backup_folder()?;
    let mut error = String::new();
    let mut typed = String::new();
    let mut focus = 0;
    let archive = loop {
        let actions = [
            l.pick("Choose file", "Выбрать файл"),
            l.pick("Enter path", "Ввести путь"),
            l.pick("Back", "Назад"),
        ];
        let body = format!("{}\n{error}", l.pick("Restores this computer’s settings and profiles. The servers have separate backups.",
                "Восстанавливает настройки и профили на компьютере. Для серверов нужны отдельные копии."));
        focus = ui::select(l, title, &body, &actions, focus, None)?;
        let selected = match focus {
            0 => input::browse(&folder, true, l),
            1 => ui::edit(l, title, &typed).and_then(|v| {
                typed = v;
                input::path(&typed)
            }),
            _ => return Ok(false),
        };
        let path = match selected {
            Ok(p) => p,
            Err(e) if e.is::<Back>() => continue,
            Err(e) => {
                error = format!("{e:#}");
                continue;
            }
        };
        if let Some(p) = path.parent() {
            folder = p.to_owned();
        }
        match backup::check_archive(&path, l) {
            Ok(()) => break path,
            Err(e) => error = format!("{e:#}"),
        }
    };
    let mut config = args.ssh_config.clone();
    loop {
        let body = format!(
            "{}\n{}",
            archive.display(),
            config
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
        match ui::menu(
            l,
            title,
            &body,
            &[
                l.pick("Restore", "Восстановить"),
                l.pick("Choose SSH config", "Выбрать SSH-конфиг"),
                l.pick("Cancel", "Отмена"),
            ],
        )? {
            0 => break,
            1 => match input::browse(&folder, true, l) {
                Ok(p) => config = Some(p),
                Err(e) if e.is::<Back>() => {}
                Err(e) => return Err(e),
            },
            _ => return Ok(false),
        }
    }
    crate::backup_with_picker(
        &stack.store,
        &archive,
        false,
        l,
        config.as_deref(),
        |pairs| {
            let labels: Vec<_> = pairs
                .iter()
                .map(|(id, pair)| format!("A {} · B {} · {id}", pair.a.v4, pair.b.v4))
                .collect();
            let index = ui::select(
                l,
                l.pick("Choose the active pair", "Выберите пару серверов"),
                "",
                &labels,
                0,
                None,
            )?;
            Ok(pairs[index].0.clone())
        },
    )?;
    stack.hosts = crate::hosts(args, &stack.store)?;
    ui::notice(
        stack.store.language(),
        title,
        l.pick("Backup restored", "Копия восстановлена"),
    )?;
    Ok(true)
}

#[derive(Default)]
struct Workspace {
    devices: Devices,
    tunnel: Tunnel,
    scope: Option<(PathBuf, Group)>,
    focus: ui::HomeFocus,
}
impl Workspace {
    fn bind(&mut self, stack: &Stack, g: Group) {
        let key = (stack.root(), g);
        if self.scope.as_ref() != Some(&key) {
            if self.scope.as_ref().is_none_or(|(root, _)| *root != key.0) {
                self.tunnel = Tunnel::default();
            }
            self.scope = Some(key);
            self.devices = Devices::default();
            self.focus = ui::HomeFocus::default();
        }
    }
    fn setup(&mut self, stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
        let Some(verified) = pair_form::run(stack, args, l)? else {
            return Ok(());
        };
        let g = stack.group()?;
        self.bind(stack, g);
        self.tunnel.record(verified, profiles::now());
        let title = l.pick("Services installed", "Сервисы установлены");
        let mut focus = 0;
        loop {
            let actions = [
                l.pick("Connect first device", "Подключить первое устройство"),
                l.pick("Check tunnel", "Проверить туннель"),
                l.pick("Export owner profiles", "Сохранить профили владельца"),
                l.pick("Devices", "Устройства"),
            ];
            focus = ui::select(l, title, &self.tunnel.summary(l), &actions, focus, None)?;
            let result = match focus {
                0 => self.devices.add(stack, g, args, l),
                1 => self.tunnel.inspect(stack, l),
                2 => guests::export_owner(stack, &[Group::Direct, Group::Original], args, l),
                _ => return Ok(()),
            };
            match result {
                Ok(()) if focus == 0 => {
                    self.focus.commands = false;
                    return Ok(());
                }
                Ok(()) => {}
                Err(e) if e.is::<Back>() => {}
                Err(e) => ui::notice(l, title, &format!("{e:#}"))?,
            }
        }
    }
    fn servers(&mut self, stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
        let title = l.pick("Servers", "Серверы");
        let mut focus = 0;
        loop {
            let body = format!(
                "A · {}\nB · {}\n{}",
                stack.hosts.a,
                stack.hosts.b,
                self.tunnel.summary(l)
            );
            let actions = [
                l.pick("Check tunnel", "Проверить туннель"),
                l.pick("Look up a website", "Проверить сайт"),
                l.pick("Profile group", "Группа профилей"),
                l.pick("Run setup again", "Повторить установку"),
                l.pick("Back", "Назад"),
            ];
            focus = ui::select(l, title, &body, &actions, focus, None)?;
            let result = (|| -> Result<bool> {
                match focus {
                    0 => self.tunnel.inspect(stack, l)?,
                    1 => {
                        let name = ui::edit(l, l.pick("Website or IP", "Сайт или IP"), "")?;
                        let (mut intro, mut rows) = (Vec::new(), Vec::new());
                        routes::write_route(
                            stack,
                            stack.group()?,
                            &name,
                            l,
                            &mut intro,
                            &mut rows,
                        )?;
                        intro.extend(rows);
                        ui::notice(l, &name, &String::from_utf8_lossy(&intro))?;
                    }
                    2 => {
                        let groups = [Group::Direct, Group::Original];
                        let labels = groups.map(|g| group_label(g, l));
                        let idx = ui::select(
                            l,
                            actions[2],
                            "",
                            &labels,
                            usize::from(stack.group()? == Group::Original),
                            None,
                        )?;
                        stack.select(groups[idx])?;
                        return Ok(true);
                    }
                    3 => {
                        self.setup(stack, args, l)?;
                        return Ok(true);
                    }
                    _ => return Ok(true),
                }
                Ok(false)
            })();
            match result {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) if e.is::<Back>() => {}
                Err(e) => ui::notice(l, title, &format!("{e:#}"))?,
            }
        }
    }
    fn home(&mut self, stack: &mut Stack, args: &Args, l: Language) -> Result<bool> {
        let g = stack.group()?;
        self.bind(stack, g);
        let rows = self.devices.rows(stack, g, l)?;
        let labels: Vec<_> = rows
            .iter()
            .map(|row| {
                let duplicate = rows
                    .iter()
                    .filter(|other| other.name(l) == row.name(l))
                    .take(2)
                    .count()
                    > 1;
                row.list_label(l, duplicate)
            })
            .collect();
        let tools = [
            l.pick("Add device", "Добавить устройство"),
            l.pick("Refresh devices", "Обновить устройства"),
            l.pick("Check tunnel", "Проверить туннель"),
            l.pick("Add a batch", "Добавить несколько"),
            l.pick("Servers", "Серверы"),
            l.pick("Settings", "Настройки"),
            l.pick("Quit", "Выход"),
        ];
        let preview: Vec<_> = rows.iter().map(|r| guests::preview(r, l)).collect();
        let mut body = format!("{}\n{}", group_label(g, l), self.tunnel.summary(l));
        let status = self.devices.status(l);
        if !status.is_empty() {
            body.push('\n');
            body.push_str(&status);
        }
        if rows.is_empty() {
            body.push_str(l.pick("\nNo saved devices", "\nСохранённых устройств пока нет"));
        }
        if let Some(index) = self.devices.index(&rows) {
            self.focus.row = index;
        } else if self.devices.selected.take().is_some() {
            ui::notice(
                l,
                l.pick("Devices", "Устройства"),
                l.pick(
                    "The selected device is no longer listed.",
                    "Выбранного устройства больше нет в списке.",
                ),
            )?;
        }
        let page = ui::DeviceList {
            names: &labels,
            previews: &preview,
            commands: &tools,
            status: &body,
        };
        self.focus = match page.choose(l, self.focus) {
            Ok(focus) => focus,
            Err(e) if e.is::<Back>() => return Ok(false),
            Err(e) => return Err(e),
        };
        if let Some(selected) = rows.get(self.focus.row) {
            self.devices.select(selected);
        }
        if !self.focus.commands {
            self.devices
                .card(stack, g, args, l, &rows[self.focus.row], None)?;
        } else {
            match self.focus.command {
                0 => {
                    self.devices.add(stack, g, args, l)?;
                    self.focus.commands = false;
                }
                1 => self.devices.refresh(stack, g)?,
                2 => self.tunnel.inspect(stack, l)?,
                3 => batch::run(stack, g, args, l)?,
                4 => self.servers(stack, args, l)?,
                5 => self.settings(stack, args, l)?,
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
    fn settings(&mut self, stack: &mut Stack, args: &Args, l: Language) -> Result<()> {
        let title = l.pick("Settings", "Настройки");
        let choices = [
            l.pick("Save backup", "Сохранить копию"),
            l.pick("Restore a backup", "Восстановить копию"),
            "English / Русский",
            l.pick("Back", "Назад"),
        ];
        let mut focus = 0;
        loop {
            focus = ui::select(l, title, "", &choices, focus, None)?;
            let result = (|| -> Result<bool> {
                match focus {
                    0 => {
                        let path = input::destination(
                            stack.store.backup_folder()?.join("VPNAccess.tvpn"),
                            Some("VPNAccess.tvpn"),
                            l,
                        )?;
                        backup_action(&stack.store, &path, true, l, None)?;
                        ui::notice(l, choices[0], &path.display().to_string())?;
                    }
                    1 => {
                        if restore(stack, args, l)? {
                            *self = Self::default();
                            return Ok(true);
                        }
                    }
                    2 => {
                        language(stack, l)?;
                        return Ok(true);
                    }
                    _ => return Ok(true),
                }
                Ok(false)
            })();
            match result {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) if e.is::<Back>() => {}
                Err(e) => ui::notice(l, title, &format!("{e:#}"))?,
            }
        }
    }
}
fn language(stack: &Stack, l: Language) -> Result<()> {
    stack.store.set_language(if l == Language::En {
        Language::Ru
    } else {
        Language::En
    })
}
fn group_label(g: Group, l: Language) -> &'static str {
    match g {
        Group::Direct => l.pick("VPN on A (Russia)", "VPN на A (Россия)"),
        Group::Original => l.pick("VPN on B via A", "VPN на B через A"),
    }
}
pub(super) fn run(stack: &mut Stack, args: &Args, mut l: Language) -> Result<()> {
    let mut app = Workspace::default();
    loop {
        let known =
            stack.hosts.validate().is_ok() && stack.root().join("deployment.json").is_file();
        let result = if known {
            app.home(stack, args, l)
        } else {
            let labels = [
                l.pick("Set up two servers", "Настроить два сервера"),
                l.pick("Restore a backup", "Восстановить копию"),
                "English / Русский",
                l.pick("Quit", "Выход"),
            ];
            match ui::menu(l, "VPN Access", super::home_status(l, false), &labels) {
                Ok(0) => app.setup(stack, args, l).map(|_| true),
                Ok(1) => restore(stack, args, l).map(|_| true),
                Ok(2) => language(stack, l).map(|_| true),
                Ok(_) => Ok(false),
                Err(e) if e.is::<Back>() => Ok(false),
                Err(e) => Err(e),
            }
        };
        match result {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(e) if e.is::<Back>() => {}
            Err(e) => ui::notice(l, "VPN Access", &format!("{e:#}"))?,
        }
        l = stack.store.language();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpn_domain::Hosts;
    use vpn_platform::store::Store;

    #[test]
    fn last_check_and_previous_success_belong_to_one_pair() {
        let temp = tempfile::tempdir().unwrap();
        let mut stack = Stack {
            store: Store::new(temp.path().join("state")),
            hosts: Hosts::default(),
            batch: true,
        };
        let mut app = Workspace::default();
        app.bind(&stack, Group::Direct);
        assert!(app.tunnel.summary(Language::En).contains("unchecked"));
        app.tunnel.record(true, 10);
        app.tunnel.record(false, 20);
        let status = app.tunnel.summary(Language::En);
        assert!(
            status.contains("unconfirmed")
                && status.contains(&time(10))
                && status.contains(&time(20))
        );
        stack.hosts.b = "another-pair".into();
        app.bind(&stack, Group::Direct);
        assert!(app.tunnel.summary(Language::En).contains("unchecked"));
        assert!(app.tunnel.last_verified.is_none());
    }
}
