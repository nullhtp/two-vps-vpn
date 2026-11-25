mod tui;
use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, ValueEnum};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use vpn_application::{format_json, Stack};
use vpn_domain::{
    batch_names, compose,
    deployment::{Deployment, Request, SiteRoute},
    numbered_names,
    routing::{destination, route_path},
    DeviceName, Group, Hosts, Language, Role,
};
use vpn_platform::{
    backup,
    store::{self, Store},
};

#[derive(Clone, Copy, ValueEnum, Debug)]
enum Action {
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
    #[arg(value_enum, default_value = "access")]
    action: Action,
    #[arg(help = "Device name, website, backup file, or name list (- for stdin)")]
    device: Option<String>,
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
fn confirm(yes: bool, l: Language, label: &str) -> Result<()> {
    if !yes {
        let answer = ask(&format!("{} [{}]", label, l.pick("y/N", "д/Н")))?;
        ensure!(
            matches!(answer.to_lowercase().as_str(), "д" | "да" | "y" | "yes"),
            "Cancelled"
        );
    }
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
fn backup_action(store: &Store, path: &Path, export: bool, l: Language) -> Result<()> {
    let pass = rpassword::prompt_password(l.pick("Backup password: ", "Пароль копии: "))?;
    let n = if export {
        let again = rpassword::prompt_password(l.pick("Repeat password: ", "Повторите пароль: "))?;
        ensure!(pass == again, "Passwords differ");
        backup::export(store, path, &pass, None)?
    } else {
        backup::restore(store, path, &pass)?
    };
    println!("{} {n}", l.pick("Files processed", "Обработано файлов"));
    Ok(())
}
fn hosts(args: &Args, store: &Store) -> Result<Hosts> {
    let mut h = store.hosts()?.unwrap_or_default();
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
    Ok(h)
}
fn required(args: &Args) -> Result<&str> {
    args.device
        .as_deref()
        .context("Enter a device name, destination or filename")
}
fn route(stack: &Stack, g: Group, name: &str) -> Result<()> {
    let target = destination(name)?;
    let rows: Value = stack.query(g, |pair| Request::Route {
        pair,
        destination: target,
    })?;
    let entries: Vec<SiteRoute> = serde_json::from_value(rows["addresses"].clone())?;
    for entry in entries {
        println!(
            "{}  {}",
            entry.ip,
            entry.exit.map(|exit| route_path(g, exit)).unwrap_or("—")
        );
    }
    Ok(())
}
fn execute(args: &Args, stack: &Stack, l: Language) -> Result<()> {
    let g = match args.group {
        Some(s) => s.into(),
        None => stack.group()?,
    };
    match args.action {
        Action::Access => return tui::run(stack, args, l),
        Action::Plan | Action::Install => {
            let (session, p) = stack.plan(&args.sni)?;
            describe(&p, l);
            if matches!(args.action, Action::Install) {
                confirm(
                    args.yes,
                    l,
                    l.pick(
                        "Install this container stack on the displayed servers?",
                        "Установить контейнеры на эти серверы?",
                    ),
                )?;
                paths(&stack.install(
                    session,
                    args.image.as_deref(),
                    args.image_sha256.as_deref(),
                    &p,
                )?);
            }
        }
        Action::Status | Action::Versions => println!(
            "{}",
            format_json(&stack.both(|pair| Request::Status { pair })?)?
        ),
        Action::Check | Action::Diagnose => println!("{}", format_json(&stack.check()?)?),
        Action::AlertsStatus | Action::AlertsOn | Action::AlertsOff => {
            let enabled = match args.action {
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
        Action::Share => paths(&stack.share(g, &[DeviceName::parse(required(args)?)?])?),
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
            paths(&stack.share(g, &names)?);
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
        Action::Route => route(stack, g, required(args)?)?,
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
            matches!(args.action, Action::BackupExport),
            l,
        )?,
        Action::Compose => unreachable!(),
    }
    Ok(())
}
fn run() -> Result<()> {
    let args = Args::parse();
    if args.self_test || args.app_version {
        println!("VPNAccess {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if matches!(args.action, Action::Compose) {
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
    if matches!(args.action, Action::BackupExport | Action::BackupRestore) {
        return backup_action(
            &store,
            Path::new(required(&args)?),
            matches!(args.action, Action::BackupExport),
            l,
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
