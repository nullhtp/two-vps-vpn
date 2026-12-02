use super::{devices::find_local_profile, json_result, parse_json};
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    WebApp,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, fs, sync::Arc};
use vpn_domain::{DeviceName, Group};
use vpn_platform::sharing;

fn xray_qr(link: Option<String>) -> Result<Option<Value>> {
    link.map(|link| Ok(json!({"qr_svg": sharing::vless_qr_svg(&link)?, "link": link})))
        .transpose()
}

pub(super) fn owner_qr(app: &Arc<WebApp>) -> HttpResponse {
    let stack = app.stack();
    let l = stack.store.language();
    let result = (|| -> Result<Value> {
        let group = stack.group()?;
        let files = stack.owner_profile_files(group)?;
        let conf = files.iter().find(|(name, _)| name == "A-AmneziaVPN.conf");
        let qr = conf
            .map(|(_, path)| sharing::qr_bundle(path, &DeviceName::parse("Owner")?, l))
            .transpose()?;
        Ok(json!({"qr": qr, "xray": xray_qr(stack.owner_xray_link(group)?)?}))
    })();
    json_result(result, l)
}

pub(super) fn owner_files(app: &Arc<WebApp>) -> HttpResponse {
    let l = app.store.language();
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

pub(super) fn download_owner(app: &Arc<WebApp>, filename: &str) -> HttpResponse {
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
    HttpResponse::new(200, "OK", "application/octet-stream", bytes).with_header(
        "Content-Disposition",
        format!("attachment; filename=\"{filename}\""),
    )
}

pub(super) fn device_qr_response(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let l = app.store.language();
    let stack = app.stack();
    let group = stack.group().unwrap_or(Group::Direct);
    let profile = match find_local_profile(&stack, group, id, l) {
        Ok(p) => p,
        Err(e) => return HttpResponse::json(404, &map_error(&e, None, l)),
    };
    match profile.qr_bundle(&stack, group, l) {
        Ok(bundle) => {
            let xray = match profile.guest_xray_link(&stack, group).and_then(xray_qr) {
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

pub(super) fn device_download_conf(app: &Arc<WebApp>, id: &str) -> HttpResponse {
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

pub(super) fn device_download_card(app: &Arc<WebApp>, id: &str) -> HttpResponse {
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

pub(super) fn download_xray(app: &Arc<WebApp>, id: &str) -> HttpResponse {
    let stack = app.stack();
    let l = stack.store.language();
    let result = (|| -> Result<String> {
        let group = stack.group()?;
        find_local_profile(&stack, group, id, l)?
            .guest_xray_link(&stack, group)?
            .context("No saved Xray link")
    })();
    match result {
        Ok(link) => HttpResponse::text(200, "text/plain; charset=utf-8", link)
            .with_header("Content-Disposition", "attachment; filename=\"Xray.txt\""),
        Err(e) => HttpResponse::json(404, &map_error(&e, None, l)),
    }
}

pub(super) fn batch_zip(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
    #[derive(Deserialize)]
    struct Selection {
        ids: Vec<String>,
        group: Option<Group>,
        #[serde(default)]
        expected_keys: HashMap<String, String>,
    }
    let body: Selection = match parse_json(req) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let stack = app.stack();
    let l = stack.store.language();
    let result = (|| -> Result<Vec<u8>> {
        ensure!(
            (1..=vpn_domain::devices::MAX_DEVICES).contains(&body.ids.len()),
            "Select devices from the completed batch"
        );
        let group = stack.group()?;
        ensure!(
            body.group.is_none_or(|g| g == group),
            "Device group changed"
        );
        let saved = stack.saved_devices(group, l)?;
        let mut selected = Vec::new();
        for id in body.ids {
            let profile = saved
                .iter()
                .find(|p| p.storage_id() == id)
                .context("Saved device profile not found")?;
            ensure!(
                body.expected_keys
                    .get(&id)
                    .is_none_or(|key| profile.cached_key() == Some(key)),
                "Device identity changed"
            );
            selected.push(profile);
        }
        stack.batch_archive(group, &selected, l)
    })();
    match result {
        Ok(bytes) => HttpResponse::new(200, "OK", "application/zip", bytes).with_header(
            "Content-Disposition",
            "attachment; filename=\"VPN-profiles.zip\"",
        ),
        Err(e) => HttpResponse::json(422, &map_error(&e, None, l)),
    }
}
