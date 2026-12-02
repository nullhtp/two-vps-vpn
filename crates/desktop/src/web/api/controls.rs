use super::super::ops::OperationRecord;
use super::*;
use serde_json::json;

pub(super) fn xray_qr(link: Option<String>) -> Result<Option<Value>> {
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

fn json_result(result: Result<Value>, l: Language) -> HttpResponse {
    match result {
        Ok(value) => HttpResponse::json(200, &value),
        Err(e) => HttpResponse::json(422, &map_error(&e, None, l)),
    }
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

pub(super) fn servers(app: &Arc<WebApp>, req: &HttpRequest) -> HttpResponse {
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
