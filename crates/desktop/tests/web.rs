use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    sync::{atomic::Ordering, Arc},
    thread,
    time::Duration,
};
use vpn_application::Stack;
use vpn_desktop::web::{
    http::{HandlerOutput, HttpRequest, HttpResponse},
    ops::WebPrompt,
    WebApp, WebConfig,
};
use vpn_domain::{
    deployment::{Deployment, PublicNode},
    keys::KeyPair,
    profile::{self, AwgProfile},
    DeviceName, Group, Hosts, Language, Role,
};
use vpn_platform::{
    ssh::{AuthDecision, AuthKind, AuthRequest, Prompt},
    store::Store,
};

fn req(method: &str, path: &str, port: u16) -> HttpRequest {
    let mut headers = BTreeMap::new();
    headers.insert("host".into(), format!("127.0.0.1:{port}"));
    HttpRequest {
        method: method.into(),
        path: path.into(),
        query: Vec::new(),
        headers,
        body: Vec::new(),
    }
}

fn call(app: &Arc<WebApp>, r: HttpRequest) -> HttpResponse {
    match app.handle(r) {
        HandlerOutput::Response(resp) => resp,
        HandlerOutput::Sse(_) => panic!("Unexpected SSE stream for {}", app.launch_url()),
    }
}

fn authed(
    app: &Arc<WebApp>,
    method: &str,
    path: &str,
    port: u16,
    json_body: Option<Value>,
) -> HttpRequest {
    let mut r = req(method, path, port);
    r.headers
        .insert("cookie".into(), format!("vpn_session={}", app.session_id));
    r.headers
        .insert("origin".into(), format!("http://127.0.0.1:{port}"));
    if matches!(method, "POST" | "DELETE" | "PUT" | "PATCH") {
        r.headers
            .insert("x-vpn-token".into(), app.csrf_token.clone());
    }
    if let Some(val) = json_body {
        r.body = serde_json::to_vec(&val).unwrap();
    }
    r
}

fn seed_configured_store(store: &Store) -> (Hosts, DeviceName) {
    let hosts = Hosts {
        a: "203.0.113.10".into(),
        b: "198.51.100.20".into(),
        ..Default::default()
    };
    store.save_hosts(&hosts).unwrap();
    store.set_language(Language::Ru).unwrap();

    let pair_root = store.root().join("containers").join(hosts.storage_id());
    let deployment = Deployment {
        format: 2,
        pair: "0123456789abcdef01".into(),
        sni: "www.wikipedia.org".into(),
        direct_sni: None,
        dedicated_bridge: false,
        a: PublicNode {
            v4: "203.0.113.10".parse().unwrap(),
            v6: "2001:db8::1".parse().unwrap(),
            tcp: 443,
            udp: 51820,
        },
        b: PublicNode {
            v4: "198.51.100.20".parse().unwrap(),
            v6: "2001:db8::2".parse().unwrap(),
            tcp: 443,
            udp: 51821,
        },
        relay_tcp: 8443,
        relay_udp: 51822,
        transit: 51823,
    };
    vpn_platform::store::write_json(&pair_root.join("deployment.json"), &deployment).unwrap();

    let owner_dir = pair_root.join("direct").join("profiles");
    fs::create_dir_all(&owner_dir).unwrap();
    fs::write(
        owner_dir.join("A-AmneziaVPN.conf"),
        b"[Interface]\nPrivateKey = x\n",
    )
    .unwrap();

    let phone = DeviceName::parse("Мамин телефон").unwrap();
    let guest_dir = pair_root.join("direct").join("guests").join(phone.key_id());
    fs::create_dir_all(&guest_dir).unwrap();
    let key = KeyPair::generate().unwrap();
    let peer = KeyPair::generate().unwrap();
    let conf = AwgProfile {
        address: "10.8.0.2/32",
        private: &key.private,
        dns: "1.1.1.1, 8.8.8.8",
        server_public: &peer.public,
        psk: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        endpoint: "203.0.113.10:51820",
        options: profile::defaults("test-header"),
    }
    .render()
    .unwrap();
    fs::write(guest_dir.join("VPN.conf"), conf).unwrap();
    vpn_platform::store::write_json(&guest_dir.join("name.json"), &phone.as_str()).unwrap();
    (hosts, phone)
}
#[cfg(unix)]
#[test]
fn web_operations_against_an_isolated_pair() {
    let status = std::process::Command::new("python3")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/web_ops.py"))
        .arg(env!("CARGO_BIN_EXE_VPNAccess"))
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn enforces_host_origin_session_and_csrf_security() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let stack = Stack {
        store,
        hosts: Hosts::default(),
        batch: false,
    };
    let port = 43210;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());

    // Wrong Host header -> 403
    let mut bad_host = req("GET", "/api/state", port);
    bad_host
        .headers
        .insert("host".into(), "evil.example.com".into());
    assert_eq!(call(&app, bad_host).status, 403);

    // Wrong Origin -> 403
    let mut bad_origin = authed(&app, "GET", "/api/state", port, None);
    bad_origin
        .headers
        .insert("origin".into(), "http://evil.example.com".into());
    assert_eq!(call(&app, bad_origin).status, 403);

    // Unauthenticated -> 403
    assert_eq!(call(&app, req("GET", "/api/state", port)).status, 403);
    assert_eq!(call(&app, req("GET", "/", port)).status, 403);

    // Bad launch token -> 403
    let mut bad_auth = req("GET", "/auth", port);
    bad_auth.query.push(("token".into(), "wrong".into()));
    assert_eq!(call(&app, bad_auth).status, 403);

    // Valid launch token -> 302 + Strict HttpOnly cookie
    let mut good_auth = req("GET", "/auth", port);
    good_auth
        .query
        .push(("token".into(), app.launch_token.clone()));
    let auth_resp = call(&app, good_auth);
    assert_eq!(auth_resp.status, 302);
    let set_cookie = auth_resp
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| v.as_str())
        .unwrap();
    assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Strict"));

    // Missing CSRF header on POST -> 403
    let mut no_csrf = authed(
        &app,
        "POST",
        "/api/language",
        port,
        Some(serde_json::json!({"language":"en"})),
    );
    no_csrf.headers.remove("x-vpn-token");
    assert_eq!(call(&app, no_csrf).status, 403);

    // Valid HTML response has strict CSP
    let html = call(&app, authed(&app, "GET", "/", port, None));
    assert_eq!(html.status, 200);
    let csp = html
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-security-policy"))
        .map(|(_, v)| v.as_str())
        .unwrap();
    assert!(csp.contains("default-src 'self'"));

    // Valid shutdown sets flag
    let stop = call(&app, authed(&app, "POST", "/api/shutdown", port, None));
    assert_eq!(stop.status, 200);
    assert!(app.shutdown.load(Ordering::Relaxed));
}

#[test]
fn offline_devices_qr_sharing_setup_validation_and_backup_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let (hosts, phone) = seed_configured_store(&store);
    let stack = Stack {
        store: store.clone(),
        hosts,
        batch: false,
    };
    let port = 43211;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());

    // State + offline devices
    let state: Value =
        serde_json::from_slice(&call(&app, authed(&app, "GET", "/api/state", port, None)).body)
            .unwrap();
    assert_eq!(state["configured"], true);
    assert_eq!(state["owner_available"], true);
    assert_eq!(state["language"], "ru");

    let devices_resp: Value =
        serde_json::from_slice(&call(&app, authed(&app, "GET", "/api/devices", port, None)).body)
            .unwrap();
    assert_eq!(devices_resp["gateway_synced"], false);
    let list = devices_resp["devices"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|d| d["id"] == "owner"));
    let phone_id = phone.key_id();
    assert!(list.iter().any(|d| d["id"] == phone_id));

    // A successful sync with an empty gateway keeps the same offline profiles available.
    *app.gateway_devices.write().unwrap() = Some(Vec::new());
    let synced: Value =
        serde_json::from_slice(&call(&app, authed(&app, "GET", "/api/devices", port, None)).body)
            .unwrap();
    assert_eq!(synced["gateway_synced"], true);
    assert_eq!(synced["devices"], devices_resp["devices"]);
    *app.gateway_devices.write().unwrap() = None;

    // Inline QR bundle & downloads
    let qr_resp = call(
        &app,
        authed(
            &app,
            "GET",
            &format!("/api/devices/{phone_id}/qr"),
            port,
            None,
        ),
    );
    assert_eq!(qr_resp.status, 200);
    let qr_json: Value = serde_json::from_slice(&qr_resp.body).unwrap();
    assert!(qr_json["qr"]["share_link"]
        .as_str()
        .unwrap()
        .starts_with("vpn://"));
    assert!(!qr_json["qr"]["chunks"].as_array().unwrap().is_empty());

    let conf_resp = call(
        &app,
        authed(
            &app,
            "GET",
            &format!("/api/devices/{phone_id}/download/conf"),
            port,
            None,
        ),
    );
    assert_eq!(conf_resp.status, 200);
    assert!(String::from_utf8(conf_resp.body)
        .unwrap()
        .contains("[Interface]"));

    let card_resp = call(
        &app,
        authed(
            &app,
            "GET",
            &format!("/api/devices/{phone_id}/download/card"),
            port,
            None,
        ),
    );
    assert_eq!(card_resp.status, 200);
    let card_html = String::from_utf8(card_resp.body).unwrap();
    assert!(card_html.contains("default-src 'none'") && card_html.contains("<svg"));

    // Owner download & revocation protection
    assert_eq!(
        call(
            &app,
            authed(
                &app,
                "GET",
                "/api/owner/download/A-AmneziaVPN.conf",
                port,
                None
            )
        )
        .status,
        200
    );
    assert_eq!(
        call(
            &app,
            authed(&app, "POST", "/api/devices/owner/revoke/verify", port, None)
        )
        .status,
        400
    );

    // Duplicate device name offers opening existing offline
    let dup = call(
        &app,
        authed(
            &app,
            "POST",
            "/api/devices/add",
            port,
            Some(serde_json::json!({"name": "мамин телефон"})),
        ),
    );
    assert_eq!(dup.status, 409);
    let dup_json: Value = serde_json::from_slice(&dup.body).unwrap();
    assert_eq!(dup_json["duplicate"], true);
    assert_eq!(dup_json["existing_id"], phone_id);

    let open_existing = call(
        &app,
        authed(
            &app,
            "POST",
            "/api/devices/add",
            port,
            Some(serde_json::json!({"name": "мамин телефон", "open_existing": true})),
        ),
    );
    assert_eq!(open_existing.status, 200);
    let open_json: Value = serde_json::from_slice(&open_existing.body).unwrap();
    assert_eq!(open_json["immediate"], true);

    // Snippet parsing & per-server validation error
    let parsed: Value = serde_json::from_slice(
        &call(
            &app,
            authed(
                &app,
                "POST",
                "/api/setup/parse-snippet",
                port,
                Some(serde_json::json!({"text": "IP: 203.0.113.55\nПорт: 2222\nПароль: pw!"})),
            ),
        )
        .body,
    )
    .unwrap();
    assert_eq!(parsed["address"], "203.0.113.55");
    assert_eq!(parsed["port"], 2222);

    let bad_setup = call(
        &app,
        authed(
            &app,
            "POST",
            "/api/setup/preflight",
            port,
            Some(serde_json::json!({
                "a": {"address": "203.0.113.10", "login": "root", "port": "22"},
                "b": {"address": "198.51.100.20", "login": "root", "port": "99999"}
            })),
        ),
    );
    assert_eq!(bad_setup.status, 422);
    let bad_json: Value = serde_json::from_slice(&bad_setup.body).unwrap();
    assert_eq!(bad_json["field_errors"][0]["server"], "B");
    assert_eq!(bad_json["field_errors"][0]["field"], "port");

    // Language switch
    let lang_resp = call(
        &app,
        authed(
            &app,
            "POST",
            "/api/language",
            port,
            Some(serde_json::json!({"language": "en"})),
        ),
    );
    assert_eq!(lang_resp.status, 200);
    assert_eq!(store.language(), Language::En);

    // Backup export + restore into a fresh store
    let export_resp = call(
        &app,
        authed(
            &app,
            "POST",
            "/api/backup/export",
            port,
            Some(serde_json::json!({"password": "backup-pass-123"})),
        ),
    );
    assert_eq!(export_resp.status, 200);
    assert!(export_resp.body.starts_with(b"TVPN-BACKUP"));

    let restored_store = Store::new(tmp.path().join("restored"));
    let restored_stack = Stack {
        store: restored_store.clone(),
        hosts: Hosts::default(),
        batch: false,
    };
    let restored_app = Arc::new(WebApp::new(&restored_stack, port, WebConfig::default()).unwrap());
    let restore_resp = call(
        &restored_app,
        authed(
            &restored_app,
            "POST",
            "/api/backup/restore",
            port,
            Some(serde_json::json!({
                "archive_base64": STANDARD.encode(&export_resp.body),
                "password": "backup-pass-123"
            })),
        ),
    );
    assert_eq!(restore_resp.status, 200);
    assert_eq!(
        restored_app
            .stack()
            .saved_devices(Group::Direct, Language::En)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn upgraded_access_settings_and_share_downloads() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let (hosts, phone) = seed_configured_store(&store);
    let stack = Stack {
        store,
        hosts,
        batch: false,
    };
    let port = 43214;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());
    let request = |method, path: &str, body| call(&app, authed(&app, method, path, port, body));
    let json = |res: HttpResponse| -> Value {
        assert_eq!(res.status, 200);
        serde_json::from_slice(&res.body).unwrap()
    };
    let guest = stack.guest_file(Group::Direct, &phone);
    let owner = stack.area(Group::Direct).join("profiles");
    let manifest = fs::read(stack.root().join("deployment.json")).unwrap();
    fs::copy(&guest, owner.join("A-AmneziaVPN.conf")).unwrap();
    let base = format!("/api/devices/{}", phone.key_id());
    assert!(json(request("GET", &format!("{base}/qr"), None))["xray"].is_null());
    for path in [guest.with_file_name("Xray.txt"), owner.join("A-Xray.txt")] {
        fs::write(path, "vless://test@vpn.example:443?sni=example.org\n").unwrap();
    }
    for path in [format!("{base}/qr"), "/api/owner/qr".into()] {
        let payload = json(request("GET", &path, None));
        assert!(payload["qr"]["share_link"]
            .as_str()
            .unwrap()
            .starts_with("vpn://"));
        assert!(payload["xray"]["qr_svg"]
            .as_str()
            .unwrap()
            .starts_with("<svg"));
    }
    assert_eq!(
        request("GET", &format!("{base}/download/xray"), None).status,
        200
    );
    let chosen = "94.140.14.14, 94.140.15.15";
    json(request(
        "POST",
        "/api/settings/dns",
        Some(serde_json::json!({"dns":chosen})),
    ));
    assert_eq!(
        request(
            "POST",
            "/api/settings/dns",
            Some(serde_json::json!({"dns":"bad"}))
        )
        .status,
        422
    );
    assert_eq!(
        json(request("GET", "/api/settings/dns", None))["dns"],
        chosen
    );
    assert_eq!(
        fs::read(stack.root().join("deployment.json")).unwrap(),
        manifest
    );
    assert!(
        String::from_utf8(request("GET", &format!("{base}/download/conf"), None).body)
            .unwrap()
            .contains(chosen)
    );
    let zip = request(
        "POST",
        "/api/devices/batch-zip",
        Some(serde_json::json!({"ids":[phone.key_id()],"group":"direct"})),
    );
    assert_eq!(zip.status, 200);
    assert!(zip.body.starts_with(b"PK\x03\x04"));
    for name in ["VPN.conf", "Setup.html", "Xray.txt"] {
        assert!(zip.body.windows(name.len()).any(|w| w == name.as_bytes()));
    }
    assert_eq!(
        json(request(
            "POST",
            "/api/sync",
            Some(serde_json::json!({"silent":true}))
        ))["skipped"],
        true
    );
    assert_eq!(
        request(
            "POST",
            "/api/alerts",
            Some(serde_json::json!({"enabled":true,"webhook":"http://example.org"}))
        )
        .status,
        422
    );
    assert_eq!(
        request(
            "POST",
            "/api/servers/rollback",
            Some(serde_json::json!({"confirmed":false}))
        )
        .status,
        400
    );
    for endpoint in ["/api/setup/preflight", "/api/setup/install"] {
        let res = request(
            "POST",
            endpoint,
            Some(
                serde_json::json!({"a":{"address":"a.example"},"b":{"address":"b.example"},"sni":"127.0.0.1"}),
            ),
        );
        assert_eq!(res.status, 422);
        assert_eq!(
            serde_json::from_slice::<Value>(&res.body).unwrap()["field_errors"][0]["field"],
            "sni"
        );
    }
}

#[test]
fn browser_ssh_auth_prompt_resolution_and_cancellation() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let stack = Stack {
        store,
        hosts: Hosts::default(),
        batch: false,
    };
    let port = 43212;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());

    let app_c = Arc::clone(&app);
    let op_id = app.hub.spawn(Arc::clone(&app.active_ops), move |op| {
        let prompt = WebPrompt::new(Arc::clone(&app_c.hub), Arc::clone(&op), None, None);
        let trust = prompt
            .ask(AuthRequest {
                role: Role::B,
                host: "198.51.100.20".into(),
                kind: AuthKind::HostKey,
                fingerprint: Some("SHA256:test".into()),
                raw_prompt: "continue connecting?".into(),
            })
            .unwrap();
        assert!(matches!(trust, AuthDecision::TrustHost(true)));

        let pw = prompt
            .ask(AuthRequest {
                role: Role::B,
                host: "198.51.100.20".into(),
                kind: AuthKind::Password,
                fingerprint: None,
                raw_prompt: "password:".into(),
            })
            .unwrap();
        assert!(matches!(pw, AuthDecision::Cancel));
    });

    let rec = app.hub.get(&op_id).unwrap();
    let prompt_id = loop {
        let (evs, _) = rec.snapshot_from(0);
        if let Some((_, data)) = evs.iter().find(|(name, _)| name == "auth_prompt") {
            let v: Value = serde_json::from_str(data).unwrap();
            break v["prompt_id"].as_str().unwrap().to_owned();
        }
        thread::sleep(Duration::from_millis(10));
    };

    let trust_resp = call(
        &app,
        authed(
            &app,
            "POST",
            &format!("/api/auth/{prompt_id}"),
            port,
            Some(serde_json::json!({"trust": true})),
        ),
    );
    assert_eq!(trust_resp.status, 200);

    // Wait for second prompt then cancel the operation
    loop {
        let (evs, _) = rec.snapshot_from(1);
        if evs.iter().any(|(name, _)| name == "auth_prompt") {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let cancel_resp = call(
        &app,
        authed(
            &app,
            "POST",
            &format!("/api/events/{op_id}/cancel"),
            port,
            None,
        ),
    );
    assert_eq!(cancel_resp.status, 200);
    while !rec.is_finished() {
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn embedded_frontend_assets_are_offline_bilingual_and_csp_clean() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let stack = Stack {
        store,
        hosts: Hosts::default(),
        batch: false,
    };
    let port = 43213;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());

    for path in ["/", "/styles.css"] {
        let resp = call(&app, authed(&app, "GET", path, port, None));
        assert_eq!(resp.status, 200, "failed asset {path}");
        let body = String::from_utf8(resp.body).unwrap();
        assert!(!body.contains("http://"), "external http:// in {path}");
        assert!(!body.contains("https://"), "external https:// in {path}");
        assert!(!body.contains("onclick="), "inline onclick in {path}");
        assert!(!body.contains("style="), "inline style= in {path}");
        if path == "/" {
            assert!(
                !body.contains("<script>"),
                "inline script block in index.html"
            );
            assert!(
                !body.contains("crossorigin"),
                "crossorigin attribute would drop same-origin session cookies"
            );
        }
    }

    // SPA History API fallback serves the shell HTML on client routes.
    for spa_route in ["/devices", "/settings"] {
        let resp = call(&app, authed(&app, "GET", spa_route, port, None));
        assert_eq!(resp.status, 200, "failed SPA route {spa_route}");
        let csp = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-security-policy"))
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert!(csp.contains("default-src 'self'"));
    }

    let app_js =
        String::from_utf8(call(&app, authed(&app, "GET", "/app.js", port, None)).body).unwrap();
    for forbidden in [
        "fetch(\"http",
        "src=\"http",
        "href=\"http",
        "url(http",
        "fonts.googleapis",
        "cdn.",
        "onclick=\"",
        "onclick='",
        "setAttribute(\"onclick",
    ] {
        assert!(
            !app_js.contains(forbidden),
            "unexpected {forbidden} in /app.js"
        );
    }
    assert!(app_js.contains("Intl.RelativeTimeFormat") && app_js.contains("Intl.DateTimeFormat"));
    assert!(app_js.contains("Настроить мой VPN") && app_js.contains("Set up my VPN"));
    assert!(
        app_js.contains("Как зарегистрировать два VPS")
            && app_js.contains("How to register two VPS servers")
            && app_js.contains("/guide/step-1-order.webp")
    );
}

#[test]
fn guide_images_require_auth_and_serve_embedded_webp_with_csp() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("state"));
    let stack = Stack {
        store,
        hosts: Hosts::default(),
        batch: false,
    };
    let port = 43214;
    let app = Arc::new(WebApp::new(&stack, port, WebConfig::default()).unwrap());

    // Unauthenticated and bad Host requests are rejected with 403.
    assert_eq!(
        call(&app, req("GET", "/guide/step-1-order.webp", port)).status,
        403
    );
    let mut bad_host = authed(&app, "GET", "/guide/step-1-order.webp", port, None);
    bad_host
        .headers
        .insert("host".into(), "evil.example.com".into());
    assert_eq!(call(&app, bad_host).status, 403);

    // Authenticated requests for all 5 bundled guide WebP images succeed with image/webp + CSP.
    for filename in [
        "step-1-order.webp",
        "step-2-datacenter.webp",
        "step-3-tariff.webp",
        "step-4-os-network.webp",
        "step-5-email.webp",
    ] {
        let resp = call(
            &app,
            authed(&app, "GET", &format!("/guide/{filename}"), port, None),
        );
        assert_eq!(resp.status, 200, "failed guide image {filename}");
        assert!(
            resp.body.len() >= 12 && &resp.body[..4] == b"RIFF" && &resp.body[8..12] == b"WEBP",
            "{filename} is not a valid WebP payload"
        );
        let content_type = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert_eq!(content_type, "image/webp");
        let csp = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-security-policy"))
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert!(csp.contains("default-src 'self'"));
    }

    // Unknown and traversal paths return 404 when authenticated.
    for missing in [
        "/guide/nonexistent.webp",
        "/guide/noext",
        "/guide/../index.html",
    ] {
        assert_eq!(
            call(&app, authed(&app, "GET", missing, port, None)).status,
            404,
            "expected 404 for {missing}"
        );
    }
}
