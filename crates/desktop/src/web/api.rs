mod controls;
use super::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{run_handshake_poll, OpEvent, WebPrompt},
    PendingPreflight, TunnelSnapshot, WebApp,
};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use vpn_application::{
    access::GuestProfile,
    health::{Gateway, ServerCheck},
    saved::DeviceProfile,
    InstallEvent, Stack,
};
use vpn_domain::{
    batch_names,
    deployment::{Deployment, Device, Request, SiteRoute},
    digest,
    hosts::{parse_hosting_snippet, valid_host},
    numbered_names,
    routing::destination,
    DeviceName, Group, Hosts, Language, Role,
};
use vpn_platform::{backup, sharing, ssh};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn parse_json<T: for<'de> Deserialize<'de>>(req: &HttpRequest) -> Result<T, HttpResponse> {
    serde_json::from_slice(&req.body).map_err(|e| {
        HttpResponse::json(
            400,
            &serde_json::json!({"error": format!("Invalid JSON: {e}")}),
        )
    })
}

fn invalid_resp(l: Language, msg_en: &str, msg_ru: &str) -> HttpResponse {
    HttpResponse::json(400, &serde_json::json!({ "error": l.pick(msg_en, msg_ru) }))
}

#[derive(Serialize)]
pub struct StateResponse<'a> {
    pub csrf_token: &'a str,
    pub language: Language,
    pub configured: bool,
    pub group: Group,
    pub hosts: Option<HostsPublic>,
    pub tunnel: Option<TunnelSnapshot>,
    pub owner_available: bool,
    pub app_key_enrolled: bool,
    pub versions: Value,
    pub group_counts: Value,
    pub dns: String,
    pub default_sni: String,
}

#[derive(Serialize)]
pub struct HostsPublic {
    pub a_address: String,
    pub a_login: String,
    pub a_port: Option<u16>,
    pub b_address: String,
    pub b_login: String,
    pub b_port: Option<u16>,
    pub ssh_config: Option<String>,
}

fn split_login_addr(raw: &str) -> (String, String) {
    if let Some((login, addr)) = raw.rsplit_once('@') {
        (login.to_owned(), addr.to_owned())
    } else {
        (
            if raw.is_empty() { "root" } else { "" }.to_owned(),
            raw.to_owned(),
        )
    }
}

pub fn hosts_public(hosts: &Hosts) -> HostsPublic {
    let (a_login, a_address) = split_login_addr(&hosts.a);
    let (b_login, b_address) = split_login_addr(&hosts.b);
    HostsPublic {
        a_address,
        a_login,
        a_port: hosts.a_port,
        b_address,
        b_login,
        b_port: hosts.b_port,
        ssh_config: hosts.ssh_config.as_ref().map(|p| p.display().to_string()),
    }
}

#[derive(Deserialize)]
struct LangBody {
    language: Language,
}

#[derive(Deserialize)]
struct GroupBody {
    group: Group,
}

#[derive(Deserialize)]
struct SnippetBody {
    text: String,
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

#[derive(Serialize)]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub owner: bool,
    pub local_available: bool,
    pub gateway_known: bool,
    pub seen: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_bytes: Option<u64>,
    pub public: Option<String>,
    pub duplicate_source: Option<&'static str>,
}

fn gateway_device_id(remote: &Device) -> String {
    match DeviceName::parse(&remote.name) {
        Ok(name) => name.key_id(),
        Err(_) => gateway_key_id(&remote.public),
    }
}

fn gateway_key_id(public: &str) -> String {
    format!("gw-{}", &digest(public)[..24])
}

fn gateway_matches_id(remote: &Device, id: &str) -> bool {
    if id.starts_with("gw-") {
        gateway_key_id(&remote.public) == id
    } else {
        gateway_device_id(remote) == id
    }
}

fn build_device_list(
    stack: &Stack,
    group: Group,
    cached_remote: Option<&[Device]>,
    l: Language,
) -> Result<(Vec<DeviceDto>, bool)> {
    let saved = stack.saved_devices(group, l)?;
    let owner_files = stack.owner_profile_files(group).unwrap_or_default();
    let owner_local = !owner_files.is_empty();

    let mut rows = Vec::new();
    if let Some(remote_list) = cached_remote {
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, d) in remote_list.iter().enumerate() {
            if !d.owner {
                if let Ok(name) = DeviceName::parse(&d.name) {
                    by_key.entry(name.key_id()).or_default().push(idx);
                }
            }
        }
        let mut matched_remote = HashSet::new();
        let owner_remote = remote_list.iter().find(|d| d.owner);
        if owner_local || owner_remote.is_some() {
            rows.push(DeviceDto {
                id: "owner".into(),
                name: l
                    .pick("My device (Owner)", "Моё устройство (Владелец)")
                    .into(),
                owner: true,
                local_available: owner_local,
                gateway_known: owner_remote.is_some(),
                seen: owner_remote.map(|d| d.seen),
                rx_bytes: owner_remote.and_then(|d| d.rx_bytes),
                tx_bytes: owner_remote.and_then(|d| d.tx_bytes),
                public: owner_remote.map(|d| d.public.clone()),
                duplicate_source: None,
            });
        }
        for local in &saved {
            let matching_idx = by_key.get(local.storage_id()).and_then(|indices| {
                indices.iter().copied().find(|&i| {
                    local
                        .cached_key()
                        .is_none_or(|expected| expected == remote_list[i].public)
                })
            });
            let remote = matching_idx.map(|i| {
                matched_remote.insert(i);
                &remote_list[i]
            });
            rows.push(DeviceDto {
                id: local.storage_id().to_owned(),
                name: remote
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| local.name.as_str().to_owned()),
                owner: false,
                local_available: true,
                gateway_known: remote.is_some(),
                seen: remote.map(|d| d.seen),
                rx_bytes: remote.and_then(|d| d.rx_bytes),
                tx_bytes: remote.and_then(|d| d.tx_bytes),
                public: remote
                    .map(|d| d.public.clone())
                    .or_else(|| local.cached_key().map(ToOwned::to_owned)),
                duplicate_source: None,
            });
        }
        for (i, d) in remote_list.iter().enumerate() {
            if d.owner || matched_remote.contains(&i) {
                continue;
            }
            let mut id = gateway_device_id(d);
            if saved.iter().any(|local| local.storage_id() == id) {
                id = gateway_key_id(&d.public);
            }
            rows.push(DeviceDto {
                id,
                name: d.name.clone(),
                owner: false,
                local_available: false,
                gateway_known: true,
                seen: Some(d.seen),
                rx_bytes: d.rx_bytes,
                tx_bytes: d.tx_bytes,
                public: Some(d.public.clone()),
                duplicate_source: None,
            });
        }
        // Mark duplicate display names cleanly if both a local and a distinct gateway entry share a name.
        let mut counts: HashMap<String, usize> = HashMap::new();
        for r in &rows {
            if !r.owner {
                *counts.entry(r.name.to_lowercase()).or_default() += 1;
            }
        }
        for r in &mut rows {
            if !r.owner && counts.get(&r.name.to_lowercase()).copied().unwrap_or(0) > 1 {
                r.duplicate_source = Some(if r.local_available {
                    "local"
                } else {
                    "gateway"
                });
            }
        }
        Ok((rows, true))
    } else {
        if owner_local {
            rows.push(DeviceDto {
                id: "owner".into(),
                name: l
                    .pick("My device (Owner)", "Моё устройство (Владелец)")
                    .into(),
                owner: true,
                local_available: true,
                gateway_known: false,
                seen: None,
                rx_bytes: None,
                tx_bytes: None,
                public: None,
                duplicate_source: None,
            });
        }
        for local in saved {
            rows.push(DeviceDto {
                id: local.storage_id().to_owned(),
                name: local.name.as_str().to_owned(),
                owner: false,
                local_available: true,
                gateway_known: false,
                seen: None,
                rx_bytes: None,
                tx_bytes: None,
                public: local.cached_key().map(ToOwned::to_owned),
                duplicate_source: None,
            });
        }
        Ok((rows, false))
    }
}

fn find_local_profile(stack: &Stack, group: Group, id: &str, l: Language) -> Result<DeviceProfile> {
    stack
        .saved_devices(group, l)?
        .into_iter()
        .find(|d| d.storage_id() == id)
        .context(l.pick(
            "Saved device profile not found on this computer",
            "Сохранённый профиль устройства не найден на этом компьютере",
        ))
}

fn install_event_progress(ev: &InstallEvent, l: Language) -> OpEvent {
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

pub fn handle_api(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    let l = app.store.language();
    let method = req.method.as_str();
    let path = req.path.as_str();

    match (method, path) {
        ("GET", "/api/state") => state_response(app),
        ("GET", "/api/owner/qr") => controls::owner_qr(app),
        ("GET", "/api/devices/next-start") => controls::next_start(app, &req),
        ("POST", "/api/devices/batch-zip") => controls::batch_zip(app, &req),
        ("POST", "/api/sync") => controls::start_sync(app, &req),
        ("GET" | "POST", "/api/alerts") => controls::alerts(app, &req),
        ("POST", "/api/servers/update" | "/api/servers/rollback") => controls::servers(app, &req),
        ("GET" | "POST", "/api/settings/dns") => controls::dns(app, &req),
        ("POST", "/api/language") => {
            let body: LangBody = match parse_json(&req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            if let Err(e) = app.store.set_language(body.language) {
                return HttpResponse::json(500, &map_error(&e, None, l));
            }
            HttpResponse::json(200, &serde_json::json!({ "language": body.language }))
        }
        ("POST", "/api/group") => {
            let body: GroupBody = match parse_json(&req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let stack = app.stack();
            if let Err(e) = stack.select(body.group) {
                return HttpResponse::json(400, &map_error(&e, None, l));
            }
            *app.gateway_devices.write().unwrap() = None;
            HttpResponse::json(200, &serde_json::json!({ "group": body.group }))
        }
        ("POST", "/api/setup/parse-snippet") => {
            let body: SnippetBody = match parse_json(&req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            HttpResponse::json(200, &parse_hosting_snippet(&body.text))
        }
        ("POST", "/api/setup/preflight") => start_preflight(app, req),
        ("POST", "/api/setup/install") => start_install(app, req),
        ("GET", "/api/devices") => {
            let stack = app.stack();
            let group = stack.group().unwrap_or(Group::Direct);
            let cached = app.gateway_devices.read().unwrap();
            match build_device_list(&stack, group, cached.as_deref(), l) {
                Ok((devices, gateway_synced)) => HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "group": group,
                        "gateway_synced": gateway_synced,
                        "devices": devices,
                    }),
                ),
                Err(e) => HttpResponse::json(500, &map_error(&e, None, l)),
            }
        }
        ("POST", "/api/devices/refresh") => start_refresh_devices(app),
        ("POST", "/api/devices/add") => start_add_device(app, req),
        ("POST", "/api/devices/batch") => start_batch_devices(app, req),
        ("GET", "/api/owner/files") => {
            let stack = app.stack();
            let group = stack.group().unwrap_or(Group::Direct);
            match stack.owner_profile_files(group) {
                Ok(files) => {
                    let names: Vec<String> = files.into_iter().map(|(n, _)| n).collect();
                    HttpResponse::json(200, &serde_json::json!({ "files": names }))
                }
                Err(e) => HttpResponse::json(500, &map_error(&e, None, l)),
            }
        }
        ("POST", "/api/health/check") => start_health_check(app, None),
        ("POST", "/api/route/check") => start_route_check(app, req),
        ("POST", "/api/backup/export") => handle_backup_export(app, req),
        ("POST", "/api/backup/restore") => handle_backup_restore(app, req),
        _ => handle_dynamic(app, req),
    }
}

fn handle_dynamic(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    let l = app.store.language();
    let method = req.method.as_str();
    let path = req.path.as_str();

    if method == "POST" {
        if let Some(op_id) = path
            .strip_prefix("/api/events/")
            .and_then(|s| s.strip_suffix("/cancel"))
        {
            let ok = app.hub.cancel_op(op_id);
            return HttpResponse::json(
                if ok { 200 } else { 404 },
                &serde_json::json!({ "ok": ok }),
            );
        }
        if let Some(prompt_id) = path.strip_prefix("/api/auth/") {
            #[derive(Deserialize)]
            struct AuthBody {
                #[serde(default)]
                value: String,
                #[serde(default)]
                trust: Option<bool>,
                #[serde(default)]
                cancel: bool,
            }
            let body: AuthBody = match parse_json(&req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let decision = if body.cancel {
                ssh::AuthDecision::Cancel
            } else if let Some(trust) = body.trust {
                ssh::AuthDecision::TrustHost(trust)
            } else {
                ssh::AuthDecision::Secret(zeroize::Zeroizing::new(body.value))
            };
            let ok = app.hub.resolve_auth(prompt_id, decision);
            return HttpResponse::json(
                if ok { 200 } else { 404 },
                &serde_json::json!({ "ok": ok }),
            );
        }
    }

    if method == "GET" {
        if let Some(filename) = path.strip_prefix("/api/owner/download/") {
            let stack = app.stack();
            let group = stack.group().unwrap_or(Group::Direct);
            let Ok(files) = stack.owner_profile_files(group) else {
                return HttpResponse::json(404, &serde_json::json!({"error": "Not found"}));
            };
            let Some((_, file_path)) = files.into_iter().find(|(n, _)| n == filename) else {
                return HttpResponse::json(404, &serde_json::json!({"error": "Not found"}));
            };
            let Ok(bytes) = fs::read(&file_path) else {
                return HttpResponse::json(500, &serde_json::json!({"error": "Read failed"}));
            };
            return HttpResponse::new(200, "OK", "application/octet-stream", bytes).with_header(
                "Content-Disposition",
                format!("attachment; filename=\"{filename}\""),
            );
        }
    }

    if let Some(rest) = path.strip_prefix("/api/devices/") {
        if method == "GET" {
            if let Some(id) = rest.strip_suffix("/qr") {
                return device_qr_response(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/conf") {
                return device_download_conf(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/xray") {
                return controls::download_xray(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/card") {
                return device_download_card(app, id);
            }
        }
        if method == "POST" {
            if let Some(id) = rest.strip_suffix("/reissue") {
                return controls::reissue(app, id, &req);
            }
            if let Some(id) = rest.strip_suffix("/handshake") {
                return start_handshake(app, id);
            }
            if let Some(id) = rest.strip_suffix("/revoke/verify") {
                return start_revoke_verify(app, id);
            }
            if let Some(id) = rest.strip_suffix("/revoke/confirm") {
                return start_revoke_confirm(app, id, &req);
            }
        }
    }

    HttpResponse::json(
        404,
        &serde_json::json!({ "error": l.pick("Not found", "Не найдено") }),
    )
}

fn state_response(app: &Arc<WebApp>) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let hosts = stack.hosts.validate().ok().map(|()| stack.hosts.clone());
    let configured = hosts.is_some() && stack.root().join("deployment.json").is_file();
    let group = stack.group().unwrap_or(Group::Direct);
    let owner_available = configured
        && stack
            .owner_profile_files(group)
            .is_ok_and(|f| !f.is_empty());
    let tunnel = app.tunnel_health.read().unwrap().clone();
    HttpResponse::json(
        200,
        &StateResponse {
            csrf_token: &app.csrf_token,
            language: l,
            configured,
            group,
            hosts: hosts.as_ref().map(hosts_public),
            tunnel,
            owner_available,
            app_key_enrolled: stack.app_key_enrolled(),
            versions: app.versions(),
            group_counts: serde_json::json!({"direct":stack.saved_devices(Group::Direct,l).unwrap_or_default().len(), "original":stack.saved_devices(Group::Original,l).unwrap_or_default().len()}),
            dns: stack
                .dns_setting()
                .unwrap_or_else(|_| vpn_domain::profile::DEFAULT_DNS.into()),
            default_sni: app.default_sni().into(),
        },
    )
}

fn start_preflight(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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

fn start_install(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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
                let now = now_secs();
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

fn start_refresh_devices(app: &Arc<WebApp>) -> HttpResponse {
    let l = app.store.language();
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let stack = app_c.stack();
        let group = stack.group().unwrap_or(Group::Direct);
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        op.push(OpEvent::Progress {
            stage: "refresh".into(),
            server: Some(if group.gateway() == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: l
                .pick(
                    "Reading connected devices from server…",
                    "Загружаем список устройств с сервера…",
                )
                .into(),
        });
        match stack.devices_with_prompt(group, &prompt) {
            Ok(list) => {
                let _ = stack.remember_device_names(group, &list);
                app_c.cache_devices(&stack, group, Some(list.clone()));
                match build_device_list(&stack, group, Some(&list), l) {
                    Ok((devices, _)) => op.push(OpEvent::Done {
                        data: serde_json::json!({ "devices": devices }),
                    }),
                    Err(e) => op.push(OpEvent::Error {
                        error: map_error(&e, None, l),
                    }),
                }
            }
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_add_device(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct AddBody {
        name: String,
        #[serde(default)]
        open_existing: bool,
    }
    let l = app.store.language();
    let body: AddBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let name = match DeviceName::parse(&body.name) {
        Ok(n) => n,
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    if name.folded() == "owner" {
        return HttpResponse::json(
            422,
            &serde_json::json!({
                "error": l.pick("Owner is reserved. Choose a device name like Alex Phone.", "Имя «Владелец» зарезервировано. Введите другое имя, например «Телефон мамы».")
            }),
        );
    }

    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let saved = stack.saved_devices(group, l).unwrap_or_default();
    let local_match = saved
        .iter()
        .find(|d| d.name.folded() == name.folded())
        .map(|d| d.storage_id().to_owned());
    let gateway_match = app
        .gateway_devices
        .read()
        .unwrap()
        .as_ref()
        .and_then(|list| {
            list.iter()
                .find(|d| {
                    !d.owner
                        && DeviceName::parse(&d.name).is_ok_and(|n| n.folded() == name.folded())
                })
                .map(gateway_device_id)
        });

    if !body.open_existing {
        if let Some(existing_id) = local_match.clone().or(gateway_match) {
            return HttpResponse::json(
                409,
                &serde_json::json!({
                    "duplicate": true,
                    "existing_id": existing_id,
                    "name": name.as_str(),
                }),
            );
        }
    } else if let Some(existing_id) = local_match {
        if let Ok(bundle) = stack.guest_qr_bundle(group, &name, None, l) {
            let msg = sharing::messenger_text(&name, l);
            return HttpResponse::json(
                200,
                &serde_json::json!({
                    "immediate": true,
                    "device_id": existing_id,
                    "qr": bundle,
                    "messenger_text": msg,
                }),
            );
        }
    }

    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let stack = app_c.stack();
        let mut profiles = [if body.open_existing {
            GuestProfile::share(name.clone())
        } else {
            GuestProfile::new_device(name.clone())
        }];
        let mut session = None;
        op.push(OpEvent::Progress {
            stage: "issuing".into(),
            server: Some(if group.gateway() == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: l
                .pick(
                    "Creating a personal VPN key…",
                    "Создаём личный ключ для устройства…",
                )
                .into(),
        });
        let res = stack.save_with_prompt(group, &mut profiles, None, &mut session, &prompt, |_| {});
        match res {
            Ok(()) => {
                if let Some(ref mut s) = session {
                    if let Ok(list) = s.devices() {
                        let _ = stack.remember_device_names(group, &list);
                        app_c.cache_devices(&stack, group, Some(list));
                    }
                }
                let public = profiles[0].public().map(ToOwned::to_owned);
                match stack.guest_qr_bundle(group, &name, public.as_deref(), l) {
                    Ok(bundle) => op.push(OpEvent::Done {
                        data: serde_json::json!({
                            "device_id": name.key_id(),
                            "public": public,
                            "qr": bundle,
                            "messenger_text": sharing::messenger_text(&name, l),
                            "is_new": !body.open_existing,
                        }),
                    }),
                    Err(e) => op.push(OpEvent::Error {
                        error: map_error(&e, None, l),
                    }),
                }
            }
            Err(e) => {
                let text = format!("{e:#}");
                if text.contains("уже существует")
                    || text.contains("already exists")
                    || text.contains("уже есть ключ")
                    || text.contains("already has a saved key")
                {
                    op.push(OpEvent::Done {
                        data: serde_json::json!({
                            "duplicate": true,
                            "existing_id": name.key_id(),
                            "name": name.as_str(),
                        }),
                    });
                } else {
                    op.push(OpEvent::Error {
                        error: map_error(&e, Some(group.gateway()), l),
                    });
                }
            }
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_batch_devices(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct BatchBody {
        #[serde(default)]
        names_text: Option<String>,
        #[serde(default)]
        prefix: Option<String>,
        #[serde(default)]
        count: Option<usize>,
        #[serde(default = "default_one")]
        start: u64,
    }
    fn default_one() -> u64 {
        1
    }
    let l = app.store.language();
    let body: BatchBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let names = if let Some(prefix) = body.prefix.as_deref().filter(|s| !s.trim().is_empty()) {
        numbered_names(prefix.trim(), body.count.unwrap_or(0), body.start)
    } else if let Some(text) = body.names_text.as_deref() {
        batch_names(text)
    } else {
        return invalid_resp(
            l,
            "Enter device names or a prefix and count",
            "Введите список имён или префикс и количество",
        );
    };
    let names = match names {
        Ok(n) if !n.is_empty() => n,
        Ok(_) => {
            return invalid_resp(
                l,
                "Enter at least one device name",
                "Введите хотя бы одно имя",
            )
        }
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    let total = names.len();
    let app_c = Arc::clone(app);
    let op_id =
        app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
            let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
            let stack = app_c.stack();
            let group = stack.group().unwrap_or(Group::Direct);
            let mut profiles: Vec<GuestProfile> =
                names.iter().cloned().map(GuestProfile::share).collect();
            let mut session = None;
            let mut done_count = 0u64;
            let res =
                stack.save_with_prompt(group, &mut profiles, None, &mut session, &prompt, |ev| {
                    match ev {
                        vpn_application::access::ShareEvent::Started(name) => {
                            op.push(OpEvent::Progress {
                                stage: "batch".into(),
                                server: None,
                                sent: Some(done_count),
                                total: Some(total as u64),
                                label: format!("{} {name}…", l.pick("Creating", "Создаём")),
                            })
                        }
                        vpn_application::access::ShareEvent::Ready(_) => {
                            done_count += 1;
                            op.push(OpEvent::Progress {
                                stage: "batch".into(),
                                server: None,
                                sent: Some(done_count),
                                total: Some(total as u64),
                                label: format!(
                                    "{} {done_count}/{total}",
                                    l.pick("Ready", "Готово")
                                ),
                            });
                        }
                    }
                });
            match res {
                Ok(()) => {
                    if let Some(ref mut s) = session {
                        if let Ok(list) = s.devices() {
                            let _ = stack.remember_device_names(group, &list);
                            app_c.cache_devices(&stack, group, Some(list));
                        }
                    }
                    let issued: Vec<Value> = names
                        .iter()
                        .zip(&profiles)
                        .map(|(n, profile)| serde_json::json!({ "id": n.key_id(), "name": n.as_str(), "public": profile.public() }))
                        .collect();
                    op.push(OpEvent::Done {
                        data: serde_json::json!({ "issued": issued, "group": group }),
                    });
                }
                Err(e) => op.push(OpEvent::Error {
                    error: map_error(&e, Some(group.gateway()), l),
                }),
            }
        });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn device_qr_response(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let profile = match find_local_profile(&stack, group, id, l) {
        Ok(p) => p,
        Err(e) => return HttpResponse::json(404, &map_error(&e, None, l)),
    };
    match profile.qr_bundle(&stack, group, l) {
        Ok(bundle) => {
            let xray = match profile
                .guest_xray_link(&stack, group)
                .and_then(controls::xray_qr)
            {
                Ok(xray) => xray,
                Err(err) => return HttpResponse::json(422, &map_error(&err, None, l)),
            };
            let messenger = sharing::messenger_text(&profile.name, l);
            HttpResponse::json(
                200,
                &serde_json::json!({
                    "qr": bundle,
                    "xray": xray,
                    "messenger_text": messenger,
                }),
            )
        }
        Err(e) => HttpResponse::json(400, &map_error(&e, None, l)),
    }
}

fn device_download_conf(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let profile = match find_local_profile(&stack, group, id, l) {
        Ok(p) => p,
        Err(e) => return HttpResponse::json(404, &map_error(&e, None, l)),
    };
    let path = match profile.stored_path(&stack, group) {
        Ok(p) => p,
        Err(e) => return HttpResponse::json(404, &map_error(&e, None, l)),
    };
    let Ok(bytes) = fs::read(&path) else {
        return HttpResponse::json(500, &serde_json::json!({ "error": "Read error" }));
    };
    let filename = format!("{}.conf", profile.name.filename(true));
    HttpResponse::new(200, "OK", "application/octet-stream", bytes).with_header(
        "Content-Disposition",
        format!("attachment; filename=\"{filename}\""),
    )
}

fn device_download_card(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let profile = match find_local_profile(&stack, group, id, l) {
        Ok(p) => p,
        Err(e) => return HttpResponse::json(404, &map_error(&e, None, l)),
    };
    let html = match profile.recipient_card(&stack, group, l) {
        Ok(h) => h,
        Err(e) => return HttpResponse::json(400, &map_error(&e, None, l)),
    };
    let filename = format!("{}-vpn-setup.html", profile.name.filename(true));
    HttpResponse::text(200, "text/html; charset=utf-8", html).with_header(
        "Content-Disposition",
        format!("attachment; filename=\"{filename}\""),
    )
}

fn start_handshake(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let public = find_local_profile(&stack, group, id, l)
        .ok()
        .and_then(|p| p.cached_key().map(ToOwned::to_owned))
        .or_else(|| {
            app.gateway_devices
                .read()
                .unwrap()
                .as_ref()
                .and_then(|list| {
                    list.iter()
                        .find(|d| !d.owner && gateway_matches_id(d, id))
                        .map(|d| d.public.clone())
                })
        });
    let Some(public) = public else {
        return invalid_resp(
            l,
            "Device public key is missing. Refresh Devices first.",
            "Не найден ключ устройства. Сначала обновите список устройств.",
        );
    };
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let stack = app_c.stack();
        match stack.device_session_with_prompt(group, &prompt) {
            Ok(session) => run_handshake_poll(session, public, op, l, now_secs),
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_revoke_verify(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    if id == "owner" {
        return invalid_resp(
            l,
            "The owner device cannot be revoked",
            "Доступ владельца нельзя отозвать",
        );
    }
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let expected_local = find_local_profile(&stack, group, id, l).ok();
    let expected_remote = app
        .gateway_devices
        .read()
        .unwrap()
        .as_ref()
        .and_then(|list| {
            list.iter()
                .find(|d| !d.owner && gateway_matches_id(d, id))
                .cloned()
        });
    let expected_public = expected_local
        .as_ref()
        .and_then(|p| p.cached_key().map(ToOwned::to_owned))
        .or_else(|| expected_remote.map(|d| d.public));

    let target_id = id.to_owned();
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let stack = app_c.stack();
        op.push(OpEvent::Progress {
            stage: "verify_revoke".into(),
            server: Some(if group.gateway() == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: l
                .pick("Verifying device on the server…", "Проверяем устройство на сервере…")
                .into(),
        });
        match stack.devices_with_prompt(group, &prompt) {
            Ok(devices) => {
                let _ = stack.remember_device_names(group, &devices);
                app_c.cache_devices(&stack, group, Some(devices.clone()));
                let matched = devices.into_iter().find(|d| {
                    if d.owner {
                        return false;
                    }
                    if let Some(exp) = &expected_public {
                        if &d.public != exp {
                            return false;
                        }
                    }
                    if let Some(local) = &expected_local {
                        return DeviceName::parse(&d.name)
                            .is_ok_and(|n| n.key_id() == local.storage_id());
                    }
                    gateway_matches_id(d, &target_id)
                });
                match matched {
                    Some(dev) => op.push(OpEvent::Done {
                        data: serde_json::json!({
                            "name": dev.name,
                            "public": dev.public,
                        }),
                    }),
                    None => op.push(OpEvent::Error {
                        error: map_error(
                            &anyhow::anyhow!(
                                "Identity could not be verified. Refresh devices and check the gateway entry."
                            ),
                            None,
                            l,
                        ),
                    }),
                }
            }
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_revoke_confirm(app: &Arc<WebApp>, id: &str, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct RevokeBody {
        name: String,
        public: String,
        group: Option<Group>,
    }
    let l = app.store.language();
    let body: RevokeBody = match parse_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let name = match DeviceName::parse(&body.name) {
        Ok(n) => n,
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    let stack = app.stack();
    let group = match stack.group() {
        Ok(group) => group,
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    if name.folded() == "owner"
        || (id != name.key_id() && id != gateway_key_id(&body.public))
        || body.group.is_some_and(|g| g != group)
    {
        return invalid_resp(
            l,
            "Device or group changed. Sync devices again.",
            "Устройство или группа изменились. Обновите устройства.",
        );
    }
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        op.push(OpEvent::Progress {
            stage: "revoking".into(),
            server: Some(if group.gateway() == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: l.pick("Revoking access…", "Отключаем доступ…").into(),
        });
        match stack.revoke_with_prompt(group, &name, &body.public, &prompt) {
            Ok(()) => {
                if let Ok(list) = stack.devices_with_prompt(group, &prompt) {
                    app_c.cache_devices(&stack, group, Some(list));
                } else {
                    app_c.cache_devices(&stack, group, None);
                }
                op.push(OpEvent::Done {
                    data: serde_json::json!({ "ok": true }),
                });
            }
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_health_check(app: &Arc<WebApp>, sync: Option<bool>) -> HttpResponse {
    let l = app.store.language();
    let app_c = Arc::clone(app);
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let web_prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let silent = sync == Some(true);
        let prompt: &dyn ssh::Prompt = if silent {
            &super::ops::SilentPrompt
        } else {
            &web_prompt
        };
        op.push(OpEvent::Progress {
            stage: "health".into(),
            server: None,
            sent: None,
            total: None,
            label: l
                .pick("Checking both VPN servers…", "Проверяем оба VPN-сервера…")
                .into(),
        });
        match stack.inspect_servers_with_prompt(
            |check| {
                if silent && matches!(check.gateway, Gateway::NoSsh(_) | Gateway::NoStatus(_)) {
                    anyhow::bail!("Background sync unavailable");
                }
                op.push(OpEvent::Progress {
                    stage: "health_server".into(),
                    server: Some(if check.role == Role::A { "A" } else { "B" }),
                    sent: None,
                    total: None,
                    label: match check.role {
                        Role::A => {
                            l.pick("Checked server A (Russia)", "Проверен сервер A (Россия)")
                        }
                        Role::B => l.pick(
                            "Checked server B (abroad)",
                            "Проверен сервер B (за рубежом)",
                        ),
                    }
                    .into(),
                });
                Ok(())
            },
            prompt,
        ) {
            Ok(checks) => {
                let verified = checks.iter().all(ServerCheck::verified);
                let mut details = Vec::new();
                for check in &checks {
                    let row = match &check.gateway {
                        Gateway::NoSsh(e) | Gateway::NoStatus(e) => {
                            format!("{} · {e:#}", check.role)
                        }
                        Gateway::Report(val) => format!("{} · {val}", check.role),
                    };
                    details.push(row);
                }
                let at = checks[1].at;
                let prev = app_c
                    .tunnel_health
                    .read()
                    .unwrap()
                    .as_ref()
                    .and_then(|t| t.last_verified);
                let snap = TunnelSnapshot {
                    checked: true,
                    verified,
                    at: Some(at),
                    last_verified: if verified { Some(at) } else { prev },
                    summary: if verified {
                        l.pick("VPN is working", "VPN работает").into()
                    } else {
                        l.pick(
                            "Connection issue detected",
                            "Проблема со связью между серверами",
                        )
                        .into()
                    },
                    details: details.join("\n"),
                };
                if app_c.stack().root() != stack.root() {
                    op.push(OpEvent::Done {
                        data: serde_json::json!({"skipped":true}),
                    });
                    return;
                }
                let versions = checks.map(|check| match check.gateway {
                    Gateway::Report(row) => row["version"].as_str().map(str::to_owned),
                    _ => None,
                });
                *app_c.server_versions.write().unwrap() = versions;
                *app_c.tunnel_health.write().unwrap() = Some(snap.clone());
                if sync.is_some() {
                    op.push(OpEvent::Progress {
                        stage: "devices".into(),
                        server: None,
                        sent: None,
                        total: None,
                        label: l
                            .pick("Refreshing gateway devices…", "Обновляем устройства шлюза…")
                            .into(),
                    });
                    match stack.devices_with_prompt(group, prompt).and_then(|list| {
                        stack.remember_device_names(group, &list)?;
                        app_c.cache_devices(&stack, group, Some(list));
                        Ok(())
                    }) {
                        Ok(()) => (),
                        Err(_) if silent => {
                            op.push(OpEvent::Done {
                                data: serde_json::json!({"skipped":true}),
                            });
                            return;
                        }
                        Err(e) => {
                            op.push(OpEvent::Error {
                                error: map_error(&e, Some(group.gateway()), l),
                            });
                            return;
                        }
                    }
                }
                op.push(OpEvent::Done {
                    data: serde_json::json!({ "tunnel": snap, "versions":app_c.versions() }),
                });
            }
            Err(_) if silent => op.push(OpEvent::Done {
                data: serde_json::json!({"skipped":true}),
            }),
            Err(e) => {
                let now = now_secs();
                let prev = app_c
                    .tunnel_health
                    .read()
                    .unwrap()
                    .as_ref()
                    .and_then(|t| t.last_verified);
                let snap = TunnelSnapshot {
                    checked: true,
                    verified: false,
                    at: Some(now),
                    last_verified: prev,
                    summary: l
                        .pick("Could not check servers", "Не удалось проверить серверы")
                        .into(),
                    details: format!("{e:#}"),
                };
                *app_c.tunnel_health.write().unwrap() = Some(snap);
                op.push(OpEvent::Error {
                    error: map_error(&e, None, l),
                });
            }
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn start_route_check(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct RouteBody {
        destination: String,
    }
    let l = app.store.language();
    let body: RouteBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let target = match destination(&body.destination) {
        Ok(t) => t,
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    let app_c = Arc::clone(app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let stack = app_c.stack();
        let group = stack.group().unwrap_or(Group::Direct);
        op.push(OpEvent::Progress {
            stage: "route".into(),
            server: Some(if group.gateway() == Role::A { "A" } else { "B" }),
            sent: None,
            total: None,
            label: l
                .pick("Checking which server opens this website…", "Проверяем, через какой сервер открывается сайт…")
                .into(),
        });
        let res: Result<Value> = stack.query_with_prompt(
            group,
            |pair| Request::Route {
                pair,
                destination: target.clone(),
            },
            &prompt,
        );
        match res {
            Ok(val) => {
                let rows: Vec<SiteRoute> =
                    serde_json::from_value(val["addresses"].clone()).unwrap_or_default();
                let has_a = rows.iter().any(|r| r.exit == Some(Role::A));
                let has_b = rows.iter().any(|r| r.exit == Some(Role::B));
                let exit_kind = match (has_a, has_b) {
                    (true, true) => "mixed",
                    (true, false) => "russia",
                    (false, true) => "abroad",
                    (false, false) => "unknown",
                };
                let summary = match exit_kind {
                    "mixed" => l.pick(
                        "This site uses multiple addresses: some open from Russia (A) and some from abroad (B).",
                        "У сайта несколько адресов: часть открывается из России (A), а часть — из-за рубежа (B).",
                    ),
                    "russia" => l.pick(
                        "Opens directly from server A in Russia (fast local access).",
                        "Открывается через сервер A в России (сайт видит российский IP).",
                    ),
                    "abroad" => l.pick(
                        "Opens through server B abroad (site sees your abroad server IP).",
                        "Открывается через сервер B за рубежом (сайт видит зарубежный IP).",
                    ),
                    _ => l.pick("Could not determine route.", "Выход для этого адреса не определён."),
                };
                let row_dtos: Vec<Value> = rows
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "ip": r.ip.to_string(),
                            "exit": r.exit.map(|role| if role == Role::A { "A" } else { "B" }),
                        })
                    })
                    .collect();
                op.push(OpEvent::Done {
                    data: serde_json::json!({
                        "destination": target,
                        "group": group,
                        "exit_kind": exit_kind,
                        "summary": summary,
                        "rows": row_dtos,
                    }),
                });
            }
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

fn handle_backup_export(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct ExportBody {
        password: String,
    }
    let l = app.store.language();
    let body: ExportBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if body.password.is_empty() {
        return invalid_resp(
            l,
            "Enter a password to protect the backup",
            "Введите пароль для защиты резервной копии",
        );
    }
    let Ok(tmp) = tempfile::Builder::new().suffix(".tvpn").tempfile() else {
        return HttpResponse::json(500, &serde_json::json!({ "error": "Temp file failed" }));
    };
    let path = tmp.path().to_owned();
    drop(tmp);
    let res = backup::export(&app.store, &path, &body.password, None);
    let bytes = res.and_then(|_| fs::read(&path).map_err(Into::into));
    let _ = fs::remove_file(&path);
    match bytes {
        Ok(data) => HttpResponse::new(200, "OK", "application/octet-stream", data).with_header(
            "Content-Disposition",
            "attachment; filename=\"vpn-access-backup.tvpn\"",
        ),
        Err(e) => HttpResponse::json(400, &map_error(&e, None, l)),
    }
}

fn handle_backup_restore(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct RestoreBody {
        archive_base64: String,
        password: String,
        #[serde(default)]
        ssh_config: Option<String>,
        #[serde(default)]
        pair_id: Option<String>,
    }
    let l = app.store.language();
    let body: RestoreBody = match parse_json(&req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Ok(bytes) = STANDARD.decode(body.archive_base64.trim()) else {
        return invalid_resp(l, "Invalid backup file encoding", "Некорректный файл копии");
    };
    let Ok(mut tmp) = tempfile::Builder::new().suffix(".tvpn").tempfile() else {
        return HttpResponse::json(500, &serde_json::json!({ "error": "Temp file failed" }));
    };
    if std::io::Write::write_all(&mut tmp, &bytes).is_err() {
        return HttpResponse::json(500, &serde_json::json!({ "error": "Temp write failed" }));
    }
    if let Err(e) = backup::check_archive(tmp.path(), l) {
        return HttpResponse::json(400, &map_error(&e, None, l));
    }
    let ssh_cfg = body
        .ssh_config
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| vpn_platform::store::expand(std::path::Path::new(s)));
    if let Some(ref cfg) = ssh_cfg {
        if !cfg.is_file() {
            return invalid_resp(l, "SSH config file not found", "Файл SSH-конфига не найден");
        }
    }

    let mut pair_choices: Option<Vec<(String, Deployment)>> = None;
    let selected_pair = body.pair_id.clone();
    let res = backup::restore_with(
        &app.store,
        tmp.path(),
        &body.password,
        ssh_cfg.as_deref(),
        |pairs| {
            if let Some(ref wanted) = selected_pair {
                ensure!(
                    pairs.iter().any(|(id, _)| id == wanted),
                    "Unknown backup pair"
                );
                Ok(wanted.clone())
            } else {
                pair_choices = Some(pairs.to_vec());
                anyhow::bail!("PAIR_CHOICE_REQUIRED")
            }
        },
    );

    if let Some(pairs) = pair_choices {
        let items: Vec<Value> = pairs
            .into_iter()
            .map(|(id, d)| serde_json::json!({ "id": id, "a_ip": d.a.v4, "b_ip": d.b.v4 }))
            .collect();
        return HttpResponse::json(
            200,
            &serde_json::json!({
                "needs_pair_choice": true,
                "pairs": items,
            }),
        );
    }

    match res {
        Ok(files) => {
            if let Ok(Some(new_hosts)) = app.store.hosts() {
                *app.hosts.write().unwrap() = new_hosts;
            }
            *app.gateway_devices.write().unwrap() = None;
            *app.tunnel_health.write().unwrap() = None;
            *app.server_versions.write().unwrap() = [None, None];
            *app.pending_preflight.lock().unwrap() = None;
            let new_lang = app.store.language();
            HttpResponse::json(
                200,
                &serde_json::json!({
                    "ok": true,
                    "files_processed": files,
                    "language": new_lang,
                }),
            )
        }
        Err(e) => HttpResponse::json(400, &map_error(&e, None, l)),
    }
}
