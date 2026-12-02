pub mod api;
mod assets;
pub mod friendly;
pub mod http;
pub mod ops;

use anyhow::Result;
use http::{ct_eq, HandlerOutput, HttpRequest, HttpResponse, SseStream};
use ops::OperationHub;
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, RwLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use vpn_application::{Pair, Stack};
use vpn_domain::{
    deployment::{Deployment, Device},
    keys::random,
    Hosts, Language,
};
use vpn_platform::store::Store;

const CSP_HEADER: &str =
    "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'";

#[derive(Clone, Debug, Default)]
pub struct WebConfig {
    pub no_open: bool,
    pub port: Option<u16>,
    pub sni: String,
    pub image: Option<PathBuf>,
    pub image_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TunnelSnapshot {
    pub checked: bool,
    pub verified: bool,
    pub at: Option<u64>,
    pub last_verified: Option<u64>,
    pub summary: String,
    pub details: String,
}

struct PendingPreflight {
    hosts: Hosts,
    deployment: Deployment,
    sni: String,
    enroll_key: bool,
    pair: Pair,
    created_at: Instant,
}

pub struct WebApp {
    pub launch_token: String,
    pub session_id: String,
    pub csrf_token: String,
    expected_host: RwLock<String>,
    expected_origin: RwLock<String>,
    pub shutdown: Arc<AtomicBool>,
    pub active_clients: Arc<AtomicUsize>,
    pub had_client: Arc<AtomicBool>,
    pub last_activity: Arc<AtomicU64>,
    pub active_ops: Arc<AtomicUsize>,
    pub store: Store,
    pub hosts: RwLock<Hosts>,
    pub batch: bool,
    pub config: WebConfig,
    pub hub: Arc<OperationHub>,
    pub gateway_devices: RwLock<Option<Vec<Device>>>,
    pub tunnel_health: RwLock<Option<TunnelSnapshot>>,
    server_versions: RwLock<[Option<String>; 2]>,
    pending_preflight: Mutex<Option<PendingPreflight>>,
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl WebApp {
    pub fn new(stack: &Stack, port: u16, config: WebConfig) -> Result<Self> {
        let launch_token = hex::encode(random::<32>()?);
        let session_id = hex::encode(random::<32>()?);
        let csrf_token = hex::encode(random::<32>()?);
        let expected_host = format!("127.0.0.1:{port}");
        let expected_origin = format!("http://{expected_host}");
        Ok(Self {
            launch_token,
            session_id,
            csrf_token,
            expected_host: RwLock::new(expected_host),
            expected_origin: RwLock::new(expected_origin),
            shutdown: Arc::new(AtomicBool::new(false)),
            active_clients: Arc::new(AtomicUsize::new(0)),
            had_client: Arc::new(AtomicBool::new(false)),
            last_activity: Arc::new(AtomicU64::new(unix_secs())),
            active_ops: Arc::new(AtomicUsize::new(0)),
            store: stack.store.clone(),
            hosts: RwLock::new(stack.hosts.clone()),
            batch: stack.batch,
            config,
            hub: Arc::new(OperationHub::new()),
            gateway_devices: RwLock::new(None),
            tunnel_health: RwLock::new(None),
            server_versions: RwLock::new([None, None]),
            pending_preflight: Mutex::new(None),
        })
    }

    pub fn stack(&self) -> Stack {
        Stack {
            store: self.store.clone(),
            hosts: self.hosts.read().unwrap().clone(),
            batch: self.batch,
        }
    }
    fn default_sni(&self) -> &str {
        if self.config.sni.is_empty() {
            "www.wikipedia.org"
        } else {
            &self.config.sni
        }
    }
    fn versions(&self) -> serde_json::Value {
        let pair = self.server_versions.read().unwrap();
        serde_json::json!({"a": pair[0], "b": pair[1], "bundled": env!("CARGO_PKG_VERSION")})
    }
    fn cache_devices(&self, stack: &Stack, group: vpn_domain::Group, devices: Option<Vec<Device>>) {
        let mut cache = self.gateway_devices.write().unwrap();
        if self.stack().root() == stack.root() && stack.group().ok() == Some(group) {
            *cache = devices;
        }
    }

    pub fn set_bound_port(&self, port: u16) {
        let host = format!("127.0.0.1:{port}");
        let origin = format!("http://{host}");
        *self.expected_host.write().unwrap() = host;
        *self.expected_origin.write().unwrap() = origin;
    }

    pub fn launch_url(&self) -> String {
        format!(
            "{}/auth?token={}",
            self.expected_origin.read().unwrap(),
            self.launch_token
        )
    }

    fn touch(&self) {
        self.last_activity.store(unix_secs(), Ordering::Relaxed);
    }

    fn check_origin_and_host(&self, req: &HttpRequest) -> bool {
        let expected_host = self.expected_host.read().unwrap();
        let Some(host) = req.header("host") else {
            return false;
        };
        if host != expected_host.as_str() {
            return false;
        }
        if let Some(origin) = req.header("origin") {
            let expected_origin = self.expected_origin.read().unwrap();
            if origin != expected_origin.as_str() {
                return false;
            }
        }
        true
    }

    fn check_session(&self, req: &HttpRequest) -> bool {
        req.cookie("vpn_session")
            .is_some_and(|cookie| ct_eq(cookie.as_bytes(), self.session_id.as_bytes()))
    }

    fn check_csrf(&self, req: &HttpRequest) -> bool {
        req.header("x-vpn-token")
            .is_some_and(|tok| ct_eq(tok.as_bytes(), self.csrf_token.as_bytes()))
    }

    pub fn handle(self: &Arc<Self>, req: HttpRequest) -> HandlerOutput {
        self.touch();
        if !self.check_origin_and_host(&req) {
            return HandlerOutput::Response(HttpResponse::json(
                403,
                &serde_json::json!({"error": "Invalid Host or Origin"}),
            ));
        }

        if req.method == "GET" && req.path == "/auth" {
            let ok = req
                .query_param("token")
                .is_some_and(|t| ct_eq(t.as_bytes(), self.launch_token.as_bytes()));
            if !ok {
                return HandlerOutput::Response(HttpResponse::text(
                    403,
                    "text/plain; charset=utf-8",
                    "Forbidden",
                ));
            }
            self.had_client.store(true, Ordering::Relaxed);
            let cookie = format!(
                "vpn_session={}; HttpOnly; SameSite=Strict; Path=/",
                self.session_id
            );
            return HandlerOutput::Response(
                HttpResponse::redirect("/").with_header("Set-Cookie", cookie),
            );
        }

        if !self.check_session(&req) {
            return HandlerOutput::Response(HttpResponse::json(
                403,
                &serde_json::json!({"error": "Session required"}),
            ));
        }
        self.had_client.store(true, Ordering::Relaxed);

        if req.path.starts_with("/api/")
            && matches!(req.method.as_str(), "POST" | "DELETE" | "PUT" | "PATCH")
            && !self.check_csrf(&req)
        {
            return HandlerOutput::Response(HttpResponse::json(
                403,
                &serde_json::json!({"error": "Missing or invalid CSRF token"}),
            ));
        }

        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") => HandlerOutput::Response(
                HttpResponse::text(200, "text/html; charset=utf-8", assets::INDEX_HTML)
                    .with_header("Content-Security-Policy", CSP_HEADER),
            ),
            ("GET", "/styles.css") => HandlerOutput::Response(
                HttpResponse::text(200, "text/css; charset=utf-8", assets::STYLES_CSS)
                    .with_header("Content-Security-Policy", CSP_HEADER),
            ),
            ("GET", "/app.js") => HandlerOutput::Response(
                HttpResponse::text(200, "application/javascript; charset=utf-8", assets::APP_JS)
                    .with_header("Content-Security-Policy", CSP_HEADER),
            ),
            ("GET", "/favicon.ico") => {
                HandlerOutput::Response(HttpResponse::text(204, "text/plain; charset=utf-8", ""))
            }
            ("GET", path) if path.starts_with("/guide/") => {
                let name = path.trim_start_matches("/guide/");
                match assets::guide_image(name) {
                    Some(bytes) => HandlerOutput::Response(
                        HttpResponse::new(200, "OK", "image/webp", bytes.to_vec())
                            .with_header("Content-Security-Policy", CSP_HEADER),
                    ),
                    None => HandlerOutput::Response(HttpResponse::json(
                        404,
                        &serde_json::json!({"error": "Not found"}),
                    )),
                }
            }
            ("GET", path) if !path.starts_with("/api/") && !path.contains('.') => {
                HandlerOutput::Response(
                    HttpResponse::text(200, "text/html; charset=utf-8", assets::INDEX_HTML)
                        .with_header("Content-Security-Policy", CSP_HEADER),
                )
            }
            ("GET", "/api/heartbeat") => {
                let app = Arc::clone(self);
                HandlerOutput::Sse(Box::new(move |mut sse: SseStream| {
                    app.active_clients.fetch_add(1, Ordering::Relaxed);
                    app.touch();
                    let _ = sse.send_event("ready", "{}");
                    while !app.shutdown.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_secs(5));
                        app.touch();
                        if sse.send_comment("ping").is_err() {
                            break;
                        }
                    }
                    app.active_clients.fetch_sub(1, Ordering::Relaxed);
                    app.touch();
                }))
            }
            ("POST", "/api/shutdown") => {
                self.shutdown.store(true, Ordering::Relaxed);
                HandlerOutput::Response(HttpResponse::json(200, &serde_json::json!({"ok": true})))
            }
            ("GET", path) if path.starts_with("/api/events/") => {
                let op_id = path.trim_start_matches("/api/events/").to_owned();
                let Some(rec) = self.hub.get(&op_id) else {
                    return HandlerOutput::Response(HttpResponse::json(
                        404,
                        &serde_json::json!({"error": "Operation not found"}),
                    ));
                };
                let app = Arc::clone(self);
                HandlerOutput::Sse(Box::new(move |mut sse: SseStream| {
                    let mut sent = 0usize;
                    loop {
                        let (events, finished) = rec.snapshot_from(sent);
                        for (name, data) in events {
                            if sse.send_event(&name, &data).is_err() {
                                return;
                            }
                            sent += 1;
                        }
                        if finished || app.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        rec.wait_update(Duration::from_secs(2));
                        if sse.send_comment("keepalive").is_err() {
                            break;
                        }
                    }
                }))
            }
            _ => HandlerOutput::Response(api::handle_api(self, req)),
        }
    }
}

pub fn run(original: &Stack, l: Language, config: WebConfig) -> Result<()> {
    let app = Arc::new(WebApp::new(original, 0, config.clone())?);
    let handler_app = Arc::clone(&app);
    let (addr, handle) = http::serve(
        config.port,
        Arc::clone(&app.shutdown),
        Arc::new(move |req| handler_app.handle(req)),
    )?;
    app.set_bound_port(addr.port());
    let url = app.launch_url();
    if config.no_open {
        println!("{url}");
    } else {
        println!(
            "{}",
            l.pick(
                "Opening VPN Access in your browser (you can minimize this window):",
                "Открываем VPN Access в браузере (это окно можно свернуть):"
            )
        );
        println!("{url}");
        if let Err(err) = vpn_platform::desktop::open(std::path::Path::new(&url)) {
            eprintln!(
                "{} {err}",
                l.pick(
                    "Could not open the browser automatically. Open this link manually:",
                    "Не удалось автоматически открыть браузер. Откройте эту ссылку вручную:"
                )
            );
        }
    }

    if !config.no_open {
        let idle_app = Arc::clone(&app);
        thread::spawn(move || {
            let started = unix_secs();
            while !idle_app.shutdown.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(2));
                let now = unix_secs();
                let clients = idle_app.active_clients.load(Ordering::Relaxed);
                let ops = idle_app.active_ops.load(Ordering::Relaxed);
                let had_client = idle_app.had_client.load(Ordering::Relaxed);
                let last = idle_app.last_activity.load(Ordering::Relaxed);
                if clients == 0 && ops == 0 {
                    let idle_for = now.saturating_sub(last);
                    if (had_client && idle_for >= 30)
                        || (!had_client && now.saturating_sub(started) >= 120)
                    {
                        idle_app.shutdown.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            }
        });
    }

    let _ = handle.join();
    Ok(())
}
