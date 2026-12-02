use super::{invalid_resp, json_result, operation, parse_json, setup::install_event_progress};
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{OpEvent, SilentPrompt, WebPrompt},
    unix_secs, TunnelSnapshot, WebApp,
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use vpn_application::health::{Gateway, ServerCheck};
use vpn_domain::{
    deployment::{Request, SiteRoute},
    routing::destination,
    Group, Role,
};
use vpn_platform::ssh;

pub(super) fn dns(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    let stack = app.stack();
    let result = if req.method == "POST" {
        #[derive(Deserialize)]
        struct Setting {
            dns: String,
        }
        let body: Setting = match parse_json(req) {
            Ok(b) => b,
            Err(r) => return r,
        };
        stack.set_dns_setting(&body.dns)
    } else {
        stack.dns_setting()
    };
    json_result(
        result.map(|dns| json!({"dns": dns})),
        stack.store.language(),
    )
}

pub(super) fn alerts(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct Setting {
        enabled: bool,
        webhook: Option<String>,
    }
    let (enabled, url) = if req.method == "POST" {
        let body: Setting = match parse_json(req) {
            Ok(b) => b,
            Err(r) => return r,
        };
        if let Some(url) = &body.webhook {
            if let Err(e) = vpn_domain::routing::validate_webhook(url) {
                return HttpResponse::json(422, &map_error(&e, None, app.store.language()));
            }
        }
        (Some(body.enabled), body.webhook)
    } else {
        (None, None)
    };
    operation(app, move |stack, prompt, _| {
        let rows = stack.alerts_with_prompt(enabled, url, prompt)?;
        Ok(json!({"a":rows[0],"b":rows[1]}))
    })
}

pub(super) fn update_or_rollback(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct Confirmation {
        #[serde(default)]
        confirmed: bool,
    }
    let body: Confirmation = match parse_json(req) {
        Ok(b) => b,
        Err(r) => return r,
    };
    if !body.confirmed {
        return invalid_resp(
            app.store.language(),
            "Confirm this server operation",
            "Подтвердите действие с серверами",
        );
    }
    let rollback = req.path.ends_with("/rollback");
    let state = Arc::clone(app);
    operation(app, move |stack, prompt, op| {
        if rollback {
            stack.rollback_with_prompt(prompt)?;
        } else {
            stack.update_servers_with_prompt(
                state.config.image.as_deref(),
                state.config.image_sha256.as_deref(),
                prompt,
                &mut |event| op.push(install_event_progress(&event, stack.store.language())),
            )?;
        }
        *state.gateway_devices.write().unwrap() = None;
        *state.tunnel_health.write().unwrap() = None;
        *state.server_versions.write().unwrap() = [None, None];
        Ok(json!({"ok":true}))
    })
}

pub(super) fn start_sync(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct Sync {
        #[serde(default)]
        silent: bool,
    }
    let body: Sync = match parse_json(req) {
        Ok(b) => b,
        Err(r) => return r,
    };
    if body.silent && !app.stack().app_key_enrolled() {
        return HttpResponse::json(200, &json!({"skipped":true}));
    }
    start_health_check(app, Some(body.silent))
}

pub(super) fn start_health_check(app: &Arc<WebApp>, sync: Option<bool>) -> HttpResponse {
    let l = app.store.language();
    let app_c = Arc::clone(app);
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let web_prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let silent = sync == Some(true);
        let prompt: &dyn ssh::Prompt = if silent { &SilentPrompt } else { &web_prompt };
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
                let now = unix_secs();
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

pub(super) fn start_route_check(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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
