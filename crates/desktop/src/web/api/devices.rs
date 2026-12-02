use super::{invalid_resp, operation, parse_json};
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    ops::{run_handshake_poll, OpEvent, WebPrompt},
    unix_secs, WebApp,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use vpn_application::{saved::DeviceProfile, Stack};
use vpn_domain::{deployment::Device, digest, DeviceName, Group, Language, Role};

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

pub(super) fn gateway_device_id(remote: &Device) -> String {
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
) -> Result<Vec<DeviceDto>> {
    let saved = stack.saved_devices(group, l)?;
    let owner_files = stack.owner_profile_files(group).unwrap_or_default();
    let owner_local = !owner_files.is_empty();

    let mut rows = Vec::new();
    let remote_list = cached_remote.unwrap_or_default();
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
    if cached_remote.is_none() {
        return Ok(rows);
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
    Ok(rows)
}

pub(super) fn find_local_profile(
    stack: &Stack,
    group: Group,
    id: &str,
    l: Language,
) -> Result<DeviceProfile> {
    stack
        .saved_devices(group, l)?
        .into_iter()
        .find(|d| d.storage_id() == id)
        .context(l.pick(
            "Saved device profile not found on this computer",
            "Сохранённый профиль устройства не найден на этом компьютере",
        ))
}

pub(super) fn list(app: &Arc<WebApp>) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let cached = app.gateway_devices.read().unwrap();
    match build_device_list(&stack, group, cached.as_deref(), l) {
        Ok(devices) => HttpResponse::json(
            200,
            &serde_json::json!({
                "group": group,
                "gateway_synced": cached.is_some(),
                "devices": devices,
            }),
        ),
        Err(e) => HttpResponse::json(500, &map_error(&e, None, l)),
    }
}

pub(super) fn start_refresh_devices(app: &Arc<WebApp>) -> HttpResponse {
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
                    Ok(devices) => op.push(OpEvent::Done {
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

pub(super) fn start_handshake(app: &Arc<WebApp>, id: &str) -> HttpResponse {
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
            Ok(session) => run_handshake_poll(session, public, op, l, unix_secs),
            Err(e) => op.push(OpEvent::Error {
                error: map_error(&e, Some(group.gateway()), l),
            }),
        }
    });
    HttpResponse::json(200, &serde_json::json!({ "op_id": op_id }))
}

pub(super) fn start_revoke_verify(app: &Arc<WebApp>, id: &str) -> HttpResponse {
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

pub(super) fn start_revoke_confirm(app: &Arc<WebApp>, id: &str, req: &HttpRequest) -> HttpResponse {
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

pub(super) fn reissue(app: &Arc<WebApp>, id: &str, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct Confirm {
        name: String,
        public: String,
        group: Group,
        confirmed: bool,
    }
    let body: Confirm = match parse_json(req) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let l = app.store.language();
    let name = match DeviceName::parse(&body.name) {
        Ok(n) => n,
        Err(e) => return HttpResponse::json(422, &map_error(&e, None, l)),
    };
    if !body.confirmed || name.key_id() != id || name.folded() == "owner" {
        return invalid_resp(
            l,
            "Confirm the verified gateway device",
            "Подтвердите проверенное устройство на шлюзе",
        );
    }
    let state = Arc::clone(app);
    operation(app, move |stack, prompt, _| {
        let group = stack.group()?;
        ensure!(group == body.group, "Device group changed");
        let public = stack.reissue_guest_with_prompt(group, &name, &body.public, prompt)?;
        state.cache_devices(stack, group, None);
        let qr = stack.guest_qr_bundle(group, &name, Some(&public), l)?;
        Ok(json!({"device_id":name.key_id(),"public":public,"qr":qr}))
    })
}
