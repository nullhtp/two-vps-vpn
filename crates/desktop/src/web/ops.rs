use super::friendly::{map_error, FriendlyError};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    thread,
};
use vpn_application::access::DeviceSession;
use vpn_domain::{keys::random, Language, Role};
use vpn_platform::ssh::{AuthDecision, AuthKind, AuthRequest, Interrupt, Prompt};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpEvent {
    Progress {
        stage: String,
        server: Option<&'static str>,
        sent: Option<u64>,
        total: Option<u64>,
        label: String,
    },
    AuthPrompt {
        prompt_id: String,
        role: Role,
        host: String,
        kind: AuthKind,
        fingerprint: Option<String>,
        raw_prompt: String,
    },
    Handshake {
        status: String,
        seen: Option<u64>,
        message: String,
    },
    Done {
        data: serde_json::Value,
    },
    Error {
        error: FriendlyError,
    },
}

impl OpEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Progress { .. } => "progress",
            Self::AuthPrompt { .. } => "auth_prompt",
            Self::Handshake { .. } => "handshake",
            Self::Done { .. } => "done",
            Self::Error { .. } => "error",
        }
    }
}

pub struct OperationRecord {
    events: Mutex<Vec<(String, String)>>,
    finished: AtomicBool,
    pub cancelled: AtomicBool,
    notify_lock: Mutex<()>,
    notify: Condvar,
    interrupt: Mutex<Option<Interrupt>>,
    prompt_ids: Mutex<Vec<String>>,
}

impl OperationRecord {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            finished: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            notify_lock: Mutex::new(()),
            notify: Condvar::new(),
            interrupt: Mutex::new(None),
            prompt_ids: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, event: OpEvent) {
        let name = event.event_name().to_owned();
        let data = serde_json::to_string(&event).unwrap_or_else(|_| "{}".into());
        self.events.lock().unwrap().push((name, data));
        self.notify.notify_all();
    }

    pub fn finish(&self) {
        self.finished.store(true, Ordering::Release);
        self.notify.notify_all();
    }

    pub fn set_interrupt(&self, interrupt: Option<Interrupt>) {
        *self.interrupt.lock().unwrap() = interrupt;
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    pub fn snapshot_from(&self, offset: usize) -> (Vec<(String, String)>, bool) {
        let events = self.events.lock().unwrap();
        let slice = events.get(offset..).unwrap_or(&[]).to_vec();
        (slice, self.is_finished())
    }

    pub fn wait_update(&self, timeout: std::time::Duration) {
        let guard = self.notify_lock.lock().unwrap();
        let _ = self.notify.wait_timeout(guard, timeout);
    }
}

pub struct OperationHub {
    seq: AtomicU64,
    ops: Mutex<HashMap<String, Arc<OperationRecord>>>,
    prompts: Mutex<HashMap<String, mpsc::SyncSender<AuthDecision>>>,
}

impl Default for OperationHub {
    fn default() -> Self {
        Self::new()
    }
}

impl OperationHub {
    pub fn new() -> Self {
        Self {
            seq: AtomicU64::new(1),
            ops: Mutex::new(HashMap::new()),
            prompts: Mutex::new(HashMap::new()),
        }
    }

    fn next_id(&self, prefix: &str) -> String {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let suffix = hex::encode(random::<8>().unwrap_or_default());
        format!("{prefix}-{n}-{suffix}")
    }

    pub fn spawn<F>(&self, active_ops: Arc<AtomicUsize>, task: F) -> String
    where
        F: FnOnce(Arc<OperationRecord>) + Send + 'static,
    {
        let op_id = self.next_id("op");
        let rec = Arc::new(OperationRecord::new());
        self.ops
            .lock()
            .unwrap()
            .insert(op_id.clone(), Arc::clone(&rec));
        active_ops.fetch_add(1, Ordering::Relaxed);
        thread::spawn(move || {
            task(Arc::clone(&rec));
            rec.finish();
            active_ops.fetch_sub(1, Ordering::Relaxed);
        });
        op_id
    }

    pub fn get(&self, op_id: &str) -> Option<Arc<OperationRecord>> {
        self.ops.lock().unwrap().get(op_id).cloned()
    }

    pub fn register_prompt(
        &self,
        op: &Arc<OperationRecord>,
    ) -> (String, mpsc::Receiver<AuthDecision>) {
        let prompt_id = self.next_id("auth");
        let (tx, rx) = mpsc::sync_channel(1);
        self.prompts.lock().unwrap().insert(prompt_id.clone(), tx);
        op.prompt_ids.lock().unwrap().push(prompt_id.clone());
        (prompt_id, rx)
    }

    pub fn resolve_auth(&self, prompt_id: &str, decision: AuthDecision) -> bool {
        let tx = self.prompts.lock().unwrap().remove(prompt_id);
        match tx {
            Some(sender) => sender.send(decision).is_ok(),
            None => false,
        }
    }

    pub fn cancel_op(&self, op_id: &str) -> bool {
        let Some(rec) = self.get(op_id) else {
            return false;
        };
        rec.cancelled.store(true, Ordering::Release);
        if let Some(interrupt) = rec.interrupt.lock().unwrap().as_ref() {
            interrupt.stop();
        }
        let ids: Vec<String> = rec.prompt_ids.lock().unwrap().drain(..).collect();
        for id in ids {
            let _ = self.resolve_auth(&id, AuthDecision::Cancel);
        }
        rec.notify.notify_all();
        true
    }
}

type SeededPasswords = Mutex<Vec<((Role, AuthKind), Zeroizing<String>)>>;

pub struct SilentPrompt;
impl Prompt for SilentPrompt {
    fn use_askpass(&self) -> bool {
        true
    }
    fn ask(&self, _: AuthRequest) -> Result<AuthDecision> {
        Err(vpn_platform::ssh::AuthCancelled.into())
    }
}

pub struct WebPrompt {
    hub: Arc<OperationHub>,
    op: Arc<OperationRecord>,
    seeded: SeededPasswords,
}

impl WebPrompt {
    pub fn new(
        hub: Arc<OperationHub>,
        op: Arc<OperationRecord>,
        password_a: Option<String>,
        password_b: Option<String>,
    ) -> Self {
        let mut items = Vec::new();
        for (role, pw) in [(Role::A, password_a), (Role::B, password_b)] {
            if let Some(pw) = pw.filter(|s| !s.is_empty()) {
                items.push(((role, AuthKind::Password), Zeroizing::new(pw.clone())));
                items.push(((role, AuthKind::Sudo), Zeroizing::new(pw)));
            }
        }
        Self {
            hub,
            op,
            seeded: Mutex::new(items),
        }
    }
}

impl Prompt for WebPrompt {
    fn use_askpass(&self) -> bool {
        true
    }

    fn ask(&self, request: AuthRequest) -> Result<AuthDecision> {
        if self.op.cancelled.load(Ordering::Acquire) {
            return Ok(AuthDecision::Cancel);
        }
        if matches!(request.kind, AuthKind::Password | AuthKind::Sudo) {
            let mut seeded = self.seeded.lock().unwrap();
            if let Some(idx) = seeded
                .iter()
                .position(|((r, k), _)| *r == request.role && *k == request.kind)
            {
                let (_, secret) = seeded.remove(idx);
                return Ok(AuthDecision::Secret(secret));
            }
        }
        let (prompt_id, rx) = self.hub.register_prompt(&self.op);
        self.op.push(OpEvent::AuthPrompt {
            prompt_id: prompt_id.clone(),
            role: request.role,
            host: request.host,
            kind: request.kind,
            fingerprint: request.fingerprint,
            raw_prompt: request.raw_prompt,
        });
        let decision = rx.recv().unwrap_or(AuthDecision::Cancel);
        let _ = self.hub.prompts.lock().unwrap().remove(&prompt_id);
        Ok(decision)
    }
}

pub fn run_handshake_poll(
    mut session: DeviceSession,
    public: String,
    op: Arc<OperationRecord>,
    l: Language,
    now_fn: fn() -> u64,
) {
    op.set_interrupt(Some(session.interrupt()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if op.cancelled.load(Ordering::Acquire) {
            op.push(OpEvent::Handshake {
                status: "cancelled".into(),
                seen: None,
                message: l
                    .pick(
                        "Connection check stopped. You can connect anytime.",
                        "Проверка остановлена. Устройство можно подключить в любой момент.",
                    )
                    .into(),
            });
            break;
        }
        match session.devices() {
            Ok(rows) => match rows.into_iter().find(|d| d.public == public) {
                Some(d) if d.seen > 0 => {
                    op.push(OpEvent::Handshake {
                        status: "connected".into(),
                        seen: Some(d.seen),
                        message: l
                            .pick("Device connected!", "Устройство подключилось!")
                            .into(),
                    });
                    break;
                }
                Some(_) => {
                    if std::time::Instant::now() >= deadline {
                        op.push(OpEvent::Handshake {
                            status: "pending".into(),
                            seen: None,
                            message: l
                                .pick(
                                    "Still waiting for the phone. Scan the QR code and tap Connect, then check again.",
                                    "Телефон пока не подключился. Отсканируйте QR-код, нажмите «Подключиться» и проверьте ещё раз.",
                                )
                                .into(),
                        });
                        break;
                    }
                }
                None => {
                    op.push(OpEvent::Handshake {
                        status: "removed".into(),
                        seen: None,
                        message: l
                            .pick(
                                "This device changed or was revoked. Refresh Devices.",
                                "Это устройство было изменено или отозвано. Обновите список.",
                            )
                            .into(),
                    });
                    break;
                }
            },
            Err(err) => {
                if op.cancelled.load(Ordering::Acquire) {
                    break;
                }
                let _ = now_fn();
                op.push(OpEvent::Error {
                    error: map_error(&err, None, l),
                });
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    op.set_interrupt(None);
}
