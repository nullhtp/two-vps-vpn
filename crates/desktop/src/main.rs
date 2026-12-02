mod progress;
mod routes;
mod tui;
use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, ValueEnum};
use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use vpn_application::{
    access::{DeviceSession, GuestProfile, ShareEvent},
    format_json, Stack,
};
use vpn_desktop::web::{self, WebConfig};
use vpn_domain::{
    batch_names, compose,
    deployment::{Deployment, Request},
    numbered_names, DeviceName, Group, Hosts, Language, Role,
};
use vpn_platform::{
    backup,
    store::{self, Store},
};

#[derive(Clone, Copy, ValueEnum, Debug)]
enum Action {
    Web,
    Access,
    Plan,
    Install,
    Status,
    Check,
    Diagnose,
    Versions,
    AlertsStatus,
    AlertsOn,
    AlertsOff,
    Share,
    ShareBatch,
    Users,
    Revoke,
    Qr,
    Route,
    Rollback,
    Select,
    BackupExport,
    BackupRestore,
    Compose,
}
#[derive(Clone, Copy, ValueEnum)]
enum Selection {
    Direct,
    Original,
}
impl From<Selection> for Group {
    fn from(s: Selection) -> Self {
        match s {
            Selection::Direct => Group::Direct,
            Selection::Original => Group::Original,
        }
    }
}
#[derive(Parser)]
#[command(
    name = "VPNAccess",
    version,
    about = "Set up two containerized VPN servers and share device profiles."
)]
struct Args {
    #[arg(value_enum)]
    action: Option<Action>,
    #[arg(help = "Device name, website, backup file, or name list (- for stdin)")]
    device: Option<String>,
    #[arg(long, help = "Start the terminal interface instead of the Web UI")]
    tui: bool,
    #[arg(long, help = "Print the Web UI URL without opening a browser")]
    no_open: bool,
    #[arg(long, help = "Bind the Web UI server to a specific localhost port")]
    port: Option<u16>,
    #[arg(long)]
    a: Option<String>,
    #[arg(long)]
    b: Option<String>,
    #[arg(long)]
    a_port: Option<u16>,
    #[arg(long)]
    b_port: Option<u16>,
    #[arg(long)]
    ssh_config: Option<PathBuf>,
    #[arg(long)]
    state_dir: Option<PathBuf>,
    #[arg(
        long,
        value_name = "DIRECTORY",
        help = "Export profiles into this folder (share, share-batch, install or access)"
    )]
    output_dir: Option<PathBuf>,
    #[arg(long, value_enum)]
    group: Option<Selection>,
    #[arg(long, default_value = "www.wikipedia.org")]
    sni: String,
    #[arg(long)]
    image: Option<PathBuf>,
    #[arg(long, requires = "image")]
    image_sha256: Option<String>,
    #[arg(long)]
    prefix: Option<String>,
    #[arg(long)]
    count: Option<usize>,
    #[arg(long, default_value_t = 1)]
    start: u64,
    #[arg(long, help = "Run OpenSSH without interactive authentication")]
    batch: bool,
    #[arg(
        long,
        help = "Confirm the displayed installation, rollback or revocation"
    )]
    yes: bool,
    #[arg(long, help = "A or B (compose only)")]
    role: Option<String>,
    #[arg(long, help = "Print the NGINX stream configuration (compose only)")]
    relay: bool,
    #[arg(long, help = "Test the installed native executable locally")]
    self_test: bool,
    #[arg(long, help = "Print the native app version")]
    app_version: bool,
}
fn ask(label: &str) -> Result<String> {
    print!("{label} ");
    io::stdout().flush()?;
    let mut line = String::new();
    ensure!(io::stdin().read_line(&mut line)? > 0, "Input closed");
    Ok(line.trim().to_string())
}
fn approved(l: Language, label: &str) -> Result<bool> {
    let answer = ask(&format!("{} [{}]", label, l.pick("y/N", "д/Н")))?;
    Ok(matches!(
        answer.to_lowercase().as_str(),
        "д" | "да" | "y" | "yes"
    ))
}
fn confirm(yes: bool, l: Language, label: &str) -> Result<()> {
    ensure!(
        yes || approved(l, label)?,
        "{}",
        l.pick("Cancelled", "Отменено")
    );
    Ok(())
}
fn paths(files: &[PathBuf]) {
    for p in files {
        println!("{}", p.display())
    }
}
fn describe(p: &Deployment, l: Language) {
    println!(
        "{}  {}:{}",
        l.pick("Direct entry · A", "Прямой вход · A"),
        p.a.v4,
        p.a.tcp
    );
    println!("  Xray TCP {}    AmneziaWG UDP {}", p.a.tcp, p.a.udp);
    println!(
        "{}  {}  TCP {}  UDP {}",
        l.pick("Original entry · A → B", "Исходный вход · A → B"),
        p.a.v4,
        p.relay_tcp,
        p.relay_udp
    );
    println!("B  {}  TCP {}  UDP {}", p.b.v4, p.b.tcp, p.b.udp);
    println!("IPv6  {} ↔ {}  UDP {}", p.a.v6, p.b.v6, p.transit);
}
fn backup_action(
    store: &Store,
    path: &Path,
    export: bool,
    l: Language,
    config: Option<&Path>,
) -> Result<()> {
    backup_with_picker(store, path, export, l, config, |pairs| {
        choose_archived_pair(l, pairs)
    })
}
fn backup_with_picker(
    store: &Store,
    path: &Path,
    export: bool,
    l: Language,
    config: Option<&Path>,
    choose: impl FnOnce(&[(String, Deployment)]) -> Result<String>,
) -> Result<()> {
    let path = std::path::absolute(store::expand(path))?;
    if !export {
        backup::check_archive(&path, l)?;
    }
    let pass = rpassword::prompt_password(l.pick("Backup password: ", "Пароль копии: "))?;
    let n = if export {
        let again = rpassword::prompt_password(l.pick("Repeat password: ", "Повторите пароль: "))?;
        ensure!(
            pass == again,
            "{}",
            l.pick("Passwords differ", "Пароли не совпадают")
        );
        backup::export(store, &path, &pass, None)?
    } else {
        backup::restore_with(store, &path, &pass, config, choose)?
    };
    println!("{} {n}", l.pick("Files processed", "Обработано файлов"));
    if let Some(dir) = path.parent() {
        if let Err(err) = store.remember_backup_folder(dir) {
            eprintln!(
                "{} · {err}",
                l.pick(
                    "Could not remember the backup folder",
                    "Не удалось запомнить папку копии"
                )
            );
        }
    }
    Ok(())
}
fn choose_archived_pair(l: Language, pairs: &[(String, Deployment)]) -> Result<String> {
    println!(
        "{}",
        l.pick(
            "Choose the active pair from this older backup",
            "Выберите активную пару из этой старой копии"
        )
    );
    for (i, (id, p)) in pairs.iter().enumerate() {
        println!("{} · A {} · B {} · {}", i + 1, p.a.v4, p.b.v4, id);
    }
    loop {
        let text = ask(l.pick(
            "Pair number (Enter to cancel)",
            "Номер пары (Enter для отмены)",
        ))?;
        ensure!(!text.is_empty(), "{}", l.pick("Cancelled", "Отменено"));
        if let Some((id, _)) = text
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| pairs.get(n))
        {
            return Ok(id.clone());
        }
    }
}
fn issue_profiles(
    stack: &Stack,
    group: Group,
    profiles: &mut [GuestProfile],
    dir: Option<&Path>,
    completed: &mut usize,
    session: &mut Option<DeviceSession>,
    l: Language,
) -> Result<()> {
    let total = profiles.len();
    stack
        .save_with_session(
            group,
            &mut profiles[*completed..],
            dir,
            session,
            |event| match event {
                ShareEvent::Started(name) => eprintln!(
                    "{} {}/{} · {name}",
                    l.pick("Preparing", "Готовим"),
                    *completed + 1,
                    total
                ),
                ShareEvent::Ready(path) => {
                    *completed += 1;
                    println!("{}", path.display());
                    eprintln!("{} {}/{total}", l.pick("Ready", "Готово"), *completed);
                }
            },
        )
        .map_err(|e| profile_error(e, l))
        .with_context(|| format!("{} {}/{total}", l.pick("Saved", "Сохранено"), *completed))
}
fn profile_error(error: anyhow::Error, l: Language) -> anyhow::Error {
    if error
        .downcast_ref::<io::Error>()
        .is_some_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
    {
        error.context(l.pick(
            "A file with different contents is already there. Choose a new name or folder.",
            "Файл с таким именем уже существует и отличается. Выберите другое имя или папку.",
        ))
    } else {
        error
    }
}
fn hosts(args: &Args, store: &Store) -> Result<Hosts> {
    let mut h = store.hosts()?.unwrap_or_default();
    let previous = h.clone();
    if let Some(a) = &args.a {
        h.a = a.clone();
        h.a_port = args.a_port;
    }
    if let Some(b) = &args.b {
        h.b = b.clone();
        h.b_port = args.b_port;
    }
    if args.a_port.is_some() {
        h.a_port = args.a_port
    }
    if args.b_port.is_some() {
        h.b_port = args.b_port
    }
    if args.ssh_config.is_some() {
        h.ssh_config = args.ssh_config.clone()
    }
    if !previous.same_endpoints(&h) {
        h.profile_store = None;
    }
    Ok(h)
}
fn required(args: &Args) -> Result<&str> {
    args.device
        .as_deref()
        .context("Enter a device name, destination or filename")
}
fn execute(args: &Args, stack: &Stack, l: Language) -> Result<()> {
    let g = match args.group {
        Some(s) => s.into(),
        None => stack.group()?,
    };
    let action = effective_action(args);
    match action {
        Action::Web => {
            return web::run(
                stack,
                l,
                WebConfig {
                    no_open: args.no_open,
                    port: args.port,
                    sni: args.sni.clone(),
                    image: args.image.clone(),
                    image_sha256: args.image_sha256.clone(),
                },
            );
        }
        Action::Access => return tui::run(stack, args, l),
        Action::Plan | Action::Install => {
            let (session, p) = progress::run(l, |report| stack.plan_with(&args.sni, report))?;
            describe(&p, l);
            if matches!(action, Action::Install) {
                confirm(
                    args.yes,
                    l,
                    l.pick(
                        "Install this container stack on the displayed servers?",
                        "Установить контейнеры на эти серверы?",
                    ),
                )?;
                let files = progress::run(l, |report| {
                    stack.install_with(
                        session,
                        args.image.as_deref(),
                        args.image_sha256.as_deref(),
                        &p,
                        report,
                    )
                })?;
                if let Some(dir) = &args.output_dir {
                    for group in [Group::Direct, Group::Original] {
                        paths(
                            &stack
                                .export_owner(group, dir)
                                .map_err(|e| profile_error(e, l))?,
                        );
                    }
                } else {
                    paths(&files);
                }
            }
        }
        Action::Status | Action::Versions | Action::Check | Action::Diagnose => {
            let checks = stack.inspect_servers(|_| Ok(()))?;
            let rows: Vec<_> = checks
                .iter()
                .filter_map(|check| match &check.gateway {
                    vpn_application::health::Gateway::Report(row) => Some(row),
                    _ => None,
                })
                .collect();
            println!("{}", format_json(&rows)?);
            let verify_tunnel = matches!(action, Action::Check | Action::Diagnose);
            if rows.len() < checks.len()
                || verify_tunnel
                    && !checks
                        .iter()
                        .all(vpn_application::health::ServerCheck::verified)
            {
                tui::health::display(&checks, l, io::stderr())?;
                bail!(
                    "{}",
                    l.pick(
                        "Connection check incomplete",
                        "Связь между серверами не подтверждена"
                    )
                );
            }
        }
        Action::AlertsStatus | Action::AlertsOn | Action::AlertsOff => {
            let enabled = match action {
                Action::AlertsOn => Some(true),
                Action::AlertsOff => Some(false),
                _ => None,
            };
            println!(
                "{}",
                format_json(&stack.both(|pair| Request::Alerts {
                    pair,
                    enabled,
                    webhook: args.device.clone()
                })?)?
            );
        }
        Action::Share => {
            issue_profiles(
                stack,
                g,
                &mut [GuestProfile::share(DeviceName::parse(required(args)?)?)],
                args.output_dir.as_deref(),
                &mut 0,
                &mut None,
                l,
            )?;
        }
        Action::ShareBatch => {
            let names = if let Some(prefix) = &args.prefix {
                numbered_names(prefix, args.count.context("Choose --count")?, args.start)?
            } else {
                let file = required(args)?;
                let text = if file == "-" {
                    let mut text = String::new();
                    io::stdin().take(1 << 20).read_to_string(&mut text)?;
                    text
                } else {
                    fs::read_to_string(file)?
                };
                batch_names(&text)?
            };
            let mut profiles: Vec<_> = names.into_iter().map(GuestProfile::share).collect();
            issue_profiles(
                stack,
                g,
                &mut profiles,
                args.output_dir.as_deref(),
                &mut 0,
                &mut None,
                l,
            )?;
        }
        Action::Users => {
            for d in stack.devices(g)? {
                println!(
                    "{}   {}   {}",
                    d.name,
                    if d.owner { "★" } else { "" },
                    d.seen
                );
            }
        }
        Action::Revoke => {
            let n = DeviceName::parse(required(args)?)?;
            let d = stack
                .devices(g)?
                .into_iter()
                .find(|d| DeviceName::parse(&d.name).is_ok_and(|dev| dev.folded() == n.folded()))
                .context("Unknown device")?;
            confirm(
                args.yes,
                l,
                &format!("{} {}?", l.pick("Revoke", "Отозвать доступ для"), d.name),
            )?;
            stack.revoke(g, &n, &d.public)?;
        }
        Action::Qr => println!(
            "{}",
            stack.qr(g, &DeviceName::parse(required(args)?)?)?.display()
        ),
        Action::Route => routes::show(stack, g, required(args)?, l, io::stderr())?,
        Action::Rollback => {
            confirm(
                args.yes,
                l,
                l.pick(
                    "Stop both container stacks and keep their volumes?",
                    "Остановить оба стека и сохранить тома с ключами?",
                ),
            )?;
            stack.rollback()?;
        }
        Action::Select => {
            ensure!(
                args.group.is_some(),
                "Choose --group direct or --group original"
            );
            stack.select(g)?;
        }
        Action::BackupExport | Action::BackupRestore => backup_action(
            &stack.store,
            Path::new(required(args)?),
            matches!(action, Action::BackupExport),
            l,
            args.ssh_config.as_deref(),
        )?,
        Action::Compose => unreachable!(),
    }
    Ok(())
}
fn effective_action(args: &Args) -> Action {
    if args.tui {
        return Action::Access;
    }
    match args.action {
        Some(action) => action,
        None if io::stdin().is_terminal() => Action::Web,
        None => Action::Access,
    }
}
fn run() -> Result<()> {
    if std::env::var_os(vpn_platform::ssh::ASKPASS_ADDR_ENV).is_some() {
        return vpn_platform::ssh::run_askpass_child();
    }
    let mut args = Args::parse();
    if args.self_test || args.app_version {
        println!("VPNAccess {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if let Some(dir) = args.output_dir.take() {
        ensure!(
            matches!(
                args.action,
                None | Some(Action::Install | Action::Share | Action::ShareBatch | Action::Access)
            ),
            "--output-dir is supported by install, access, share and share-batch"
        );
        args.output_dir = Some(std::path::absolute(store::expand(&dir))?);
    }
    if matches!(args.action, Some(Action::Compose)) {
        let p: Deployment = serde_json::from_slice(&fs::read(required(&args)?)?)?;
        p.validate()?;
        let r = match args.role.as_deref() {
            Some("A") => Role::A,
            Some("B") => Role::B,
            _ => bail!("Choose --role A or --role B"),
        };
        if args.relay {
            print!("{}", compose::relay_config(&p, r));
        } else {
            println!("{}", format_json(&compose::project(&p, r)?)?);
        }
        return Ok(());
    }
    let store = Store::new(match &args.state_dir {
        Some(p) => p.clone(),
        None => store::state_directory()?,
    });
    let l = store.language();
    if matches!(
        args.action,
        Some(Action::BackupExport | Action::BackupRestore)
    ) {
        return backup_action(
            &store,
            Path::new(required(&args)?),
            matches!(args.action, Some(Action::BackupExport)),
            l,
            args.ssh_config.as_deref(),
        );
    }
    let stack = Stack {
        hosts: hosts(&args, &store)?,
        store,
        batch: args.batch,
    };
    execute(&args, &stack, l)
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1)
    }
}
