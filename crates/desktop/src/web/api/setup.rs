use super::parse_json;
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{OpEvent, WebPrompt},
    unix_secs, PendingPreflight, TunnelSnapshot, WebApp,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use vpn_application::{InstallEvent, Stack};
use vpn_domain::{
    hosts::{parse_hosting_snippet, valid_host},
    Hosts, Language, Role,
};

#[derive(Deserialize)]
struct SnippetBody {
    text: String,
}

pub(super) fn parse_snippet(req: &HttpRequest) -> HttpResponse {
    let body: SnippetBody = match parse_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    HttpResponse::json(200, &parse_hosting_snippet(&body.text))
}

#[derive(Clone, Deserialize)]
struct ServerCardInput {
    address: String,
    #[serde(default)]
    login: String,
    #[serde(default)]
    port: String,
    #[serde(default)]
    password: String,
}

#[derive(Deserialize)]
struct SetupRequestBody {
    #[serde(default)]
    sni: Option<String>,
    a: ServerCardInput,
    b: ServerCardInput,
    #[serde(default)]
    ssh_config: String,
    #[serde(default = "default_true")]
    enroll_key: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize)]
struct FieldError {
    server: &'static str,
    field: &'static str,
    message: String,
}

fn validate_endpoint(
    input: &ServerCardInput,
    role: Role,
    l: Language,
) -> Result<(String, Option<u16>), FieldError> {
    let server = if role == Role::A { "A" } else { "B" };
    let addr = input.address.trim();
    if addr.is_empty() || !valid_host(addr) || addr.contains('@') {
        return Err(FieldError {
            server,
            field: "address",
            message: l
                .pick(
                    "Enter a valid IP address or host name",
                    "Введите корректный IP-адрес или имя хоста",
                )
                .to_owned(),
        });
    }
    let login = input.login.trim();
    let endpoint = if login.is_empty() || login == "-" {
        addr.to_owned()
    } else {
        if !valid_host(login) || login.contains(['@', ':', '[', ']']) {
            return Err(FieldError {
                server,
                field: "login",
                message: l
                    .pick(
                        "Enter a valid SSH login (usually root)",
                        "Проверьте логин SSH (обычно root)",
                    )
                    .to_owned(),
            });
        }
        format!("{login}@{addr}")
    };
    let port_str = input.port.trim();
    let port = if port_str.is_empty() || port_str == "-" {
        None
    } else {
        let parsed = port_str
            .parse::<u16>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| FieldError {
                server,
                field: "port",
                message: l
                    .pick(
                        "SSH port must be between 1 and 65535",
                        "Порт SSH должен быть от 1 до 65535",
                    )
                    .to_owned(),
            })?;
        Some(parsed)
    };
    Ok((endpoint, port))
}

fn build_hosts(
    body: &SetupRequestBody,
    base: &Hosts,
    sni: &str,
    l: Language,
) -> Result<Hosts, Vec<FieldError>> {
    let mut errs = Vec::new();
    if !vpn_domain::deployment::valid_server_name(sni) {
        errs.push(FieldError {
            server: "A",
            field: "sni",
            message: l
                .pick(
                    "Enter a domain such as www.wikipedia.org",
                    "Введите домен, например www.wikipedia.org",
                )
                .into(),
        });
    }
    let a = match validate_endpoint(&body.a, Role::A, l) {
        Ok(v) => Some(v),
        Err(e) => {
            errs.push(e);
            None
        }
    };
    let b = match validate_endpoint(&body.b, Role::B, l) {
        Ok(v) => Some(v),
        Err(e) => {
            errs.push(e);
            None
        }
    };
    let ssh_config = if body.ssh_config.trim().is_empty() {
        None
    } else {
        let p = vpn_platform::store::expand(std::path::Path::new(body.ssh_config.trim()));
        if !p.is_file() {
            errs.push(FieldError {
                server: "A",
                field: "ssh_config",
                message: l
                    .pick("SSH config file not found", "Файл SSH-конфига не найден")
                    .to_owned(),
            });
        }
        Some(p)
    };
    if !errs.is_empty() {
        return Err(errs);
    }
    let (a_ep, a_port) = a.unwrap();
    let (b_ep, b_port) = b.unwrap();
    let mut hosts = Hosts {
        a: a_ep,
        b: b_ep,
        a_port,
        b_port,
        ssh_config,
        profile_store: base.profile_store.clone(),
        interactive_login: false,
    };
    if !base.same_endpoints(&hosts) || base.ssh_config != hosts.ssh_config {
        hosts.profile_store = None;
    }
    if hosts.a == hosts.b && hosts.a_port == hosts.b_port {
        errs.push(FieldError {
            server: "B",
            field: "address",
            message: l
                .pick(
                    "Server A and Server B must be two different VPS",
                    "Сервер A и сервер B должны быть разными серверами",
                )
                .to_owned(),
        });
        return Err(errs);
    }
    Ok(hosts)
}

pub(super) fn install_event_progress(ev: &InstallEvent, l: Language) -> OpEvent {
    match ev {
        InstallEvent::Connecting(role) => OpEvent::Progress {
            stage: "connecting".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick(
                    "Connecting to server A (Russia)…",
                    "Подключаемся к серверу A (Россия)…",
                ),
                Role::B => l.pick(
                    "Connecting to server B (abroad)…",
                    "Подключаемся к серверу B (за рубежом)…",
                ),
            }
            .to_owned(),
        },
        InstallEvent::Inspecting => OpEvent::Progress {
            stage: "inspecting".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick(
                    "Checking server compatibility and IPv6 link…",
                    "Проверяем совместимость серверов и связь по IPv6…",
                )
                .to_owned(),
        },
        InstallEvent::VerifyingImage => OpEvent::Progress {
            stage: "verifying_image".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick("Verifying server image…", "Проверяем образ сервера…")
                .to_owned(),
        },
        InstallEvent::Docker(role) => OpEvent::Progress {
            stage: "docker".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick(
                    "Preparing Docker on server A…",
                    "Подготавливаем Docker на сервере A…",
                ),
                Role::B => l.pick(
                    "Preparing Docker on server B…",
                    "Подготавливаем Docker на сервере B…",
                ),
            }
            .to_owned(),
        },
        InstallEvent::Upload { role, sent, total } => OpEvent::Progress {
            stage: "upload".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: Some(*sent),
            total: Some(*total),
            label: match role {
                Role::A => l.pick(
                    "Uploading VPN service to server A…",
                    "Загружаем сервис VPN на сервер A…",
                ),
                Role::B => l.pick(
                    "Uploading VPN service to server B…",
                    "Загружаем сервис VPN на сервер B…",
                ),
            }
            .to_owned(),
        },
        InstallEvent::LoadingImage(role) => OpEvent::Progress {
            stage: "loading_image".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick(
                    "Loading image on server A…",
                    "Распаковываем образ на сервере A…",
                ),
                Role::B => l.pick(
                    "Loading image on server B…",
                    "Распаковываем образ на сервере B…",
                ),
            }
            .to_owned(),
        },
        InstallEvent::Configuring(role) => OpEvent::Progress {
            stage: "configuring".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick("Configuring server A…", "Настраиваем сервер A…"),
                Role::B => l.pick("Configuring server B…", "Настраиваем сервер B…"),
            }
            .to_owned(),
        },
        InstallEvent::Linking => OpEvent::Progress {
            stage: "linking".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick(
                    "Connecting server A and server B together…",
                    "Связываем сервер A и сервер B защищённым каналом…",
                )
                .to_owned(),
        },
        InstallEvent::Validating(role) => OpEvent::Progress {
            stage: "validating".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick(
                    "Validating configuration on server A…",
                    "Проверяем конфигурацию на сервере A…",
                ),
                Role::B => l.pick(
                    "Validating configuration on server B…",
                    "Проверяем конфигурацию на сервере B…",
                ),
            }
            .to_owned(),
        },
        InstallEvent::Starting(role) => OpEvent::Progress {
            stage: "starting".into(),
            server: Some(if *role == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: match role {
                Role::A => l.pick("Starting VPN on server A…", "Запускаем VPN на сервере A…"),
                Role::B => l.pick("Starting VPN on server B…", "Запускаем VPN на сервере B…"),
            }
            .to_owned(),
        },
        InstallEvent::Profiles => OpEvent::Progress {
            stage: "profiles".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick("Creating owner keys…", "Создаём основные ключи владельца…")
                .to_owned(),
        },
        InstallEvent::CheckingLink => OpEvent::Progress {
            stage: "checking_link".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick(
                    "Checking that servers A and B talk to each other…",
                    "Проверяем связь между серверами A и B…",
                )
                .to_owned(),
        },
        InstallEvent::LinkReady => OpEvent::Progress {
            stage: "link_ready".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick("VPN tunnel is working!", "VPN-туннель работает!")
                .to_owned(),
        },
        InstallEvent::LinkPending(reason) => OpEvent::Progress {
            stage: "link_pending".into(),
            server: None,
            sent: None,
            total: None,
            label: reason.clone(),
        },
    }
}

pub(super) fn start_preflight(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    let l = app.store.language();
    let body: SetupRequestBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let current_hosts = app.stack().hosts;
    let sni = body.sni.as_deref().unwrap_or(app.default_sni()).to_owned();
    let hosts = match build_hosts(&body, &current_hosts, &sni, l) {
        Ok(h) => h,
        Err(field_errors) => {
            return HttpResponse::json(422, &serde_json::json!({ "field_errors": field_errors }));
        }
    };
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(
            Arc::clone(&app_c.hub),
            Arc::clone(&op),
            Some(body.a.password.clone()),
            Some(body.b.password.clone()),
        );
        let stack = Stack {
            store: app_c.store.clone(),
            hosts: hosts.clone(),
            batch: false,
        };
        let mut last_role = Some(Role::A);
        let res = stack.plan_with_prompt(
            &sni,
            &mut |ev| {
                if let InstallEvent::Connecting(r) = ev {
                    last_role = Some(r);
                } else if matches!(ev, InstallEvent::Inspecting) {
                    last_role = None;
                }
                op.push(install_event_progress(&ev, l));
            },
            &prompt,
        );
        match res {
            Ok((pair, deployment)) => {
                *app_c.pending_preflight.lock().unwrap() = Some(PendingPreflight {
                    hosts,
                    deployment: deployment.clone(),
                    sni: sni.clone(),
                    enroll_key: body.enroll_key,
                    pair,
                    created_at: std::time::Instant::now(),
                });
                op.push(OpEvent::Done {
                    data: serde_json::json!({
                        "a_ip": deployment.a.v4,
                        "sni": deployment.sni,
                        "b_ip": deployment.b.v4,
                        "ports": {
                            "a_tcp": deployment.a.tcp,
                            "a_udp": deployment.a.udp,
                            "b_tcp": deployment.b.tcp,
                            "b_udp": deployment.b.udp,
                            "relay_tcp": deployment.relay_tcp,
                            "relay_udp": deployment.relay_udp,
                            "transit": deployment.transit,
                        }
                    }),
                });
            }
            Err(err) => {
                op.push(OpEvent::Error {
                    error: map_error(&err, last_role, l),
                });
            }
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

pub(super) fn start_install(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    let l = app.store.language();
    let body: SetupRequestBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let current_hosts = app.stack().hosts;
    let sni = body.sni.as_deref().unwrap_or(app.default_sni()).to_owned();
    let hosts = match build_hosts(&body, &current_hosts, &sni, l) {
        Ok(h) => h,
        Err(field_errors) => {
            return HttpResponse::json(422, &serde_json::json!({ "field_errors": field_errors }));
        }
    };
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(
            Arc::clone(&app_c.hub),
            Arc::clone(&op),
            Some(body.a.password.clone()),
            Some(body.b.password.clone()),
        );
        let stack = Stack {
            store: app_c.store.clone(),
            hosts: hosts.clone(),
            batch: false,
        };
        let mut last_role = Some(Role::A);
        let cached = app_c.pending_preflight.lock().unwrap().take().filter(|c| {
            c.hosts.same_endpoints(&hosts)
                && c.hosts.ssh_config == hosts.ssh_config
                && c.sni == sni
                && c.enroll_key == body.enroll_key
        });
        let mut plan = || {
            stack.plan_with_prompt(
                &sni,
                &mut |ev| {
                    if let InstallEvent::Connecting(r) = ev {
                        last_role = Some(r);
                    } else if matches!(ev, InstallEvent::Inspecting) {
                        last_role = None;
                    }
                    op.push(install_event_progress(&ev, l));
                },
                &prompt,
            )
        };
        let plan_res = match cached {
            Some(c) if c.created_at.elapsed() < std::time::Duration::from_secs(600) => {
                Ok((c.pair, c.deployment))
            }
            Some(c) => plan().and_then(|(pair, current)| {
                ensure!(
                    current == c.deployment,
                    "Server addresses or ports changed. Review the new plan before installing."
                );
                Ok((pair, current))
            }),
            None => plan(),
        };
        let preflight = match plan_res {
            Ok(v) => v,
            Err(err) => {
                op.push(OpEvent::Error {
                    error: map_error(&err, last_role, l),
                });
                return;
            }
        };
        let mut link_ready = false;
        let mut link_pending_reason: Option<String> = None;
        let install_res = stack.install_reviewed(
            preflight,
            app_c.config.image.as_deref(),
            app_c.config.image_sha256.as_deref(),
            body.enroll_key,
            &prompt,
            &mut |ev| {
                match &ev {
                    InstallEvent::Connecting(r)
                    | InstallEvent::Docker(r)
                    | InstallEvent::Upload { role: r, .. }
                    | InstallEvent::LoadingImage(r)
                    | InstallEvent::Configuring(r)
                    | InstallEvent::Validating(r)
                    | InstallEvent::Starting(r) => last_role = Some(*r),
                    InstallEvent::LinkReady => {
                        link_ready = true;
                        last_role = None;
                    }
                    InstallEvent::LinkPending(msg) => {
                        link_ready = false;
                        link_pending_reason = Some(msg.clone());
                        last_role = None;
                    }
                    _ => last_role = None,
                }
                op.push(install_event_progress(&ev, l));
            },
        );
        match install_res {
            Ok(_) => {
                let same_pair = app_c.stack().root() == stack.root();
                *app_c.hosts.write().unwrap() = hosts;
                *app_c.gateway_devices.write().unwrap() = None;
                *app_c.server_versions.write().unwrap() = [None, None];
                let now = unix_secs();
                let prev_verified = app_c
                    .tunnel_health
                    .read()
                    .unwrap()
                    .as_ref()
                    .filter(|_| same_pair)
                    .and_then(|t| t.last_verified);
                *app_c.tunnel_health.write().unwrap() = Some(TunnelSnapshot {
                    checked: true,
                    verified: link_ready,
                    at: Some(now),
                    last_verified: if link_ready { Some(now) } else { prev_verified },
                    summary: if link_ready {
                        l.pick("VPN is working", "VPN работает").into()
                    } else {
                        l.pick("Connection not confirmed yet", "Связь пока не подтверждена")
                            .into()
                    },
                    details: link_pending_reason.clone().unwrap_or_default(),
                });
                op.push(OpEvent::Done {
                    data: serde_json::json!({
                        "verified": link_ready,
                        "link_pending_reason": link_pending_reason,
                        "suggested_device": l.pick("My Phone", "Мой телефон"),
                    }),
                });
            }
            Err(err) => {
                op.push(OpEvent::Error {
                    error: map_error(&err, last_role, l),
                });
            }
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}
