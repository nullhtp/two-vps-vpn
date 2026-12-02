use super::{devices::gateway_device_id, invalid_resp, json_result, parse_json};
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{OpEvent, WebPrompt},
    WebApp,
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use vpn_application::access::GuestProfile;
use vpn_domain::{batch_names, numbered_names, DeviceName, Group, Role};
use vpn_platform::sharing;

pub(super) fn start_add_device(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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

pub(super) fn start_batch_devices(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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

pub(super) fn next_start(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    let stack = app.stack();
    let l = stack.store.language();
    let result = (|| -> Result<Value> {
        let group = stack.group()?;
        let saved = stack.saved_devices(group, l)?;
        let remote = app.gateway_devices.read().unwrap();
        let names = saved
            .iter()
            .map(|p| p.name.as_str())
            .chain(remote.iter().flatten().map(|d| d.name.as_str()));
        Ok(
            json!({"start": vpn_application::saved::next_free_batch_start(req.query_param("prefix").unwrap_or("Guest"), names)?}),
        )
    })();
    json_result(result, l)
}
