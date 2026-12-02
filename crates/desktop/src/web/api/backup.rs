use super::{invalid_resp, parse_json};
use crate::web::{
    friendly::map_error,
    http::{HttpRequest, HttpResponse},
    WebApp,
};
use anyhow::ensure;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, sync::Arc};
use vpn_domain::deployment::Deployment;
use vpn_platform::backup;

pub(super) fn export(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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

pub(super) fn restore(app: &Arc<WebApp>, req: HttpRequest) -> HttpResponse {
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
