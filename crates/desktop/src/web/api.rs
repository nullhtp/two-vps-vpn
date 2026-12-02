mod backup;
mod devices;
mod issue;
mod profiles;
mod servers;
mod setup;

pub use devices::DeviceDto;

use super::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{OpEvent, OperationRecord, WebPrompt},
    TunnelSnapshot, WebApp,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use vpn_application::Stack;
use vpn_domain::{Group, Hosts, Language};
use vpn_platform::ssh;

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

fn json_result(result: Result<Value>, l: Language) -> HttpResponse {
    match result {
        Ok(value) => HttpResponse::json(200, &value),
        Err(e) => HttpResponse::json(422, &map_error(&e, None, l)),
    }
}

fn operation(
    app: &Arc<WebApp>,
    task: impl FnOnce(&Stack, &WebPrompt, &OperationRecord) -> Result<Value> + Send + 'static,
) -> HttpResponse {
    let stack = app.stack();
    let hub = Arc::clone(&app.hub);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(hub, Arc::clone(&op), None, None);
        match task(&stack, &prompt, &op) {
            Ok(data) => op.push(OpEvent::Done { data }),
            Err(err) => op.push(OpEvent::Error {
                error: map_error(&err, None, stack.store.language()),
            }),
        }
    });
    HttpResponse::json(200, &json!({"op_id":op_id}))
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

fn set_language(app: &WebApp, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct LangBody {
        language: Language,
    }

    let body: LangBody = match parse_json(req) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Err(e) = app.store.set_language(body.language) {
        return HttpResponse::json(500, &map_error(&e, None, app.store.language()));
    }
    HttpResponse::json(200, &json!({ "language": body.language }))
}

fn select_group(app: &WebApp, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct GroupBody {
        group: Group,
    }

    let body: GroupBody = match parse_json(req) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Err(e) = app.stack().select(body.group) {
        return HttpResponse::json(400, &map_error(&e, None, app.store.language()));
    }
    *app.gateway_devices.write().unwrap() = None;
    HttpResponse::json(200, &json!({ "group": body.group }))
}

pub fn handle_api(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/state") => state_response(app),
        ("POST", "/api/language") => set_language(app, &req),
        ("POST", "/api/group") => select_group(app, &req),
        ("POST", "/api/setup/parse-snippet") => setup::parse_snippet(&req),
        ("POST", "/api/setup/preflight") => setup::start_preflight(app, req),
        ("POST", "/api/setup/install") => setup::start_install(app, req),
        ("GET", "/api/devices") => devices::list(app),
        ("POST", "/api/devices/refresh") => devices::start_refresh_devices(app),
        ("POST", "/api/devices/add") => issue::start_add_device(app, req),
        ("GET", "/api/devices/next-start") => issue::next_start(app, &req),
        ("POST", "/api/devices/batch") => issue::start_batch_devices(app, req),
        ("POST", "/api/devices/batch-zip") => profiles::batch_zip(app, &req),
        ("GET", "/api/owner/files") => profiles::owner_files(app),
        ("GET", "/api/owner/qr") => profiles::owner_qr(app),
        ("POST", "/api/sync") => servers::start_sync(app, &req),
        ("POST", "/api/health/check") => servers::start_health_check(app, None),
        ("POST", "/api/route/check") => servers::start_route_check(app, req),
        ("GET" | "POST", "/api/alerts") => servers::alerts(app, &req),
        ("GET" | "POST", "/api/settings/dns") => servers::dns(app, &req),
        ("POST", "/api/servers/update" | "/api/servers/rollback") => {
            servers::update_or_rollback(app, &req)
        }
        ("POST", "/api/backup/export") => backup::export(app, req),
        ("POST", "/api/backup/restore") => backup::restore(app, req),
        _ => handle_dynamic(app, req),
    }
}

fn handle_dynamic(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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
            return profiles::download_owner(app, filename);
        }
    }

    if let Some(rest) = path.strip_prefix("/api/devices/") {
        if method == "GET" {
            if let Some(id) = rest.strip_suffix("/qr") {
                return profiles::device_qr_response(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/conf") {
                return profiles::device_download_conf(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/xray") {
                return profiles::download_xray(app, id);
            }
            if let Some(id) = rest.strip_suffix("/download/card") {
                return profiles::device_download_card(app, id);
            }
        }
        if method == "POST" {
            if let Some(id) = rest.strip_suffix("/reissue") {
                return devices::reissue(app, id, &req);
            }
            if let Some(id) = rest.strip_suffix("/handshake") {
                return devices::start_handshake(app, id);
            }
            if let Some(id) = rest.strip_suffix("/revoke/verify") {
                return devices::start_revoke_verify(app, id);
            }
            if let Some(id) = rest.strip_suffix("/revoke/confirm") {
                return devices::start_revoke_confirm(app, id, &req);
            }
        }
    }

    HttpResponse::json(
        404,
        &json!({ "error": app.store.language().pick("Not found", "Не найдено") }),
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
            group_counts: json!({
                "direct": stack.saved_devices(Group::Direct, l).unwrap_or_default().len(),
                "original": stack.saved_devices(Group::Original, l).unwrap_or_default().len(),
            }),
            dns: stack
                .dns_setting()
                .unwrap_or_else(|_| vpn_domain::profile::DEFAULT_DNS.into()),
            default_sni: app.default_sni().into(),
        },
    )
}
