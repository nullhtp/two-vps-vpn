use crate::store::{private_dir, Store};
use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    env, fmt,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, Weak,
    },
    thread,
    time::Duration,
};
use vpn_domain::{keys::random, Hosts, Role};
use zeroize::{Zeroize, Zeroizing};

const SESSION: &str = include_str!("../resources/session.sh");
pub const ASKPASS_ADDR_ENV: &str = "TVPN_ASKPASS_ADDR";
pub const ASKPASS_SECRET_ENV: &str = "TVPN_ASKPASS_SECRET";
pub const ASKPASS_BIN_ENV: &str = "TVPN_ASKPASS_BIN";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Password,
    Passphrase,
    HostKey,
    Sudo,
}

#[derive(Clone, Debug)]
pub struct AuthRequest {
    pub role: Role,
    pub host: String,
    pub kind: AuthKind,
    pub fingerprint: Option<String>,
    pub raw_prompt: String,
}

pub enum AuthDecision {
    Secret(Zeroizing<String>),
    TrustHost(bool),
    Cancel,
}

#[derive(Debug)]
pub struct AuthCancelled;

impl fmt::Display for AuthCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Authentication cancelled")
    }
}
impl std::error::Error for AuthCancelled {}

#[derive(Debug)]
pub struct UnsupportedOperation(String);
impl fmt::Display for UnsupportedOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Unsupported server operation {}", self.0)
    }
}
impl std::error::Error for UnsupportedOperation {}

pub trait Prompt: Send + Sync {
    fn ask(&self, request: AuthRequest) -> Result<AuthDecision>;
    fn use_askpass(&self) -> bool {
        false
    }
}

pub struct TerminalPrompt;

impl Prompt for TerminalPrompt {
    fn ask(&self, request: AuthRequest) -> Result<AuthDecision> {
        let label = match request.kind {
            AuthKind::Sudo => format!("sudo ({} · {}): ", request.role, request.host),
            _ => format!(
                "{} ({} · {}): ",
                request.raw_prompt, request.role, request.host
            ),
        };
        let pass = rpassword::prompt_password(label)?;
        Ok(AuthDecision::Secret(Zeroizing::new(pass)))
    }
}

pub fn classify_askpass_prompt(raw: &str) -> (AuthKind, Option<String>) {
    let lower = raw.to_lowercase();
    if lower.contains("continue connecting")
        || lower.contains("authenticity of host")
        || lower.contains("(yes/no")
    {
        let fingerprint = raw
            .split_whitespace()
            .find(|tok| tok.starts_with("SHA256:") || tok.starts_with("MD5:"))
            .map(|tok| tok.trim_end_matches(['.', ',', ')']).to_owned());
        return (AuthKind::HostKey, fingerprint);
    }
    if lower.contains("passphrase") {
        return (AuthKind::Passphrase, None);
    }
    (AuthKind::Password, None)
}

#[derive(Serialize, Deserialize)]
struct AskpassPayload {
    secret: String,
    prompt: String,
}

#[derive(Serialize, Deserialize)]
struct AskpassResponse {
    ok: bool,
    value: String,
}

impl Drop for AskpassResponse {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

enum SessionEvent {
    Password,
    Askpass {
        raw: String,
        reply: mpsc::SyncSender<Option<Zeroizing<String>>>,
    },
    Ready(BufReader<ChildStdout>, String),
    StderrLine(String),
}

struct AskpassBridge {
    addr: SocketAddr,
    secret: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl AskpassBridge {
    fn start(tx: mpsc::Sender<SessionEvent>) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let secret = hex::encode(random::<32>()?);
        let expected_secret = secret.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                        continue;
                    }
                    Err(_) => break,
                };
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                let Ok(cloned) = stream.try_clone() else {
                    continue;
                };
                let mut reader = BufReader::new(cloned);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<AskpassPayload>(line.trim()) else {
                    continue;
                };
                if !ct_eq(req.secret.as_bytes(), expected_secret.as_bytes()) {
                    continue;
                }
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if tx
                    .send(SessionEvent::Askpass {
                        raw: req.prompt,
                        reply: reply_tx,
                    })
                    .is_err()
                {
                    break;
                }
                let resp = match reply_rx.recv() {
                    Ok(Some(value)) => AskpassResponse {
                        ok: true,
                        value: value.as_str().to_owned(),
                    },
                    _ => AskpassResponse {
                        ok: false,
                        value: String::new(),
                    },
                };
                if let Ok(encoded) = serde_json::to_vec(&resp) {
                    let _ = stream.write_all(&encoded);
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                }
            }
        });
        Ok(Self {
            addr,
            secret,
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for AskpassBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Entry point when OpenSSH invokes `VPNAccess` as `SSH_ASKPASS`.
pub fn run_askpass_child() -> Result<()> {
    let addr = env::var(ASKPASS_ADDR_ENV).context("Missing askpass callback address")?;
    let secret = env::var(ASKPASS_SECRET_ENV).context("Missing askpass secret")?;
    let prompt = match env::args().nth(1) {
        Some(arg) if !arg.is_empty() => arg,
        _ => {
            let mut buf = String::new();
            let _ = io_read_to_string_bounded(&mut buf);
            buf
        }
    };
    let mut stream = TcpStream::connect(&addr).context("Connect to askpass bridge")?;
    let payload = serde_json::to_vec(&AskpassPayload { secret, prompt })?;
    stream.write_all(&payload)?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let resp: AskpassResponse =
        serde_json::from_str(line.trim()).context("Invalid askpass reply")?;
    ensure!(resp.ok, "Authentication cancelled");
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(resp.value.as_bytes())?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

fn io_read_to_string_bounded(out: &mut String) -> std::io::Result<usize> {
    std::io::stdin().take(4096).read_to_string(out)
}

pub fn app_key_path(store: &Store) -> PathBuf {
    store.root().join("ssh").join("id_ed25519")
}

pub fn existing_app_key(store: &Store) -> Option<PathBuf> {
    let path = app_key_path(store);
    path.is_file().then_some(path)
}

fn set_private_file_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn read_valid_ed25519_pub(pub_path: &Path) -> Result<String> {
    let raw = fs::read_to_string(pub_path)?;
    let line = raw.trim();
    ensure!(
        line.starts_with("ssh-ed25519 ") && !line.contains(['\r', '\n']),
        "Invalid generated SSH public key"
    );
    Ok(line.to_owned())
}

pub fn ensure_app_key(store: &Store) -> Result<(PathBuf, String)> {
    let dir = store.root().join("ssh");
    private_dir(&dir)?;
    let key = app_key_path(store);
    let pub_path = dir.join("id_ed25519.pub");
    if key.is_file() && pub_path.is_file() {
        if let Ok(pub_line) = read_valid_ed25519_pub(&pub_path) {
            set_private_file_permissions(&key)?;
            return Ok((key, pub_line));
        }
    }
    let _ = fs::remove_file(&key);
    let _ = fs::remove_file(&pub_path);
    let mut cmd = Command::new("ssh-keygen");
    cmd.args(["-t", "ed25519", "-N", "", "-C", "vpn-access", "-f"])
        .arg(&key)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().context("Run ssh-keygen")?;
    ensure!(
        out.status.success(),
        "ssh-keygen failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    set_private_file_permissions(&key)?;
    let pub_line = read_valid_ed25519_pub(&pub_path)?;
    Ok((key, pub_line))
}

pub struct Ssh {
    role: Role,
    child: Arc<Mutex<Child>>,
    input: ChildStdin,
    out: BufReader<ChildStdout>,
}
impl Drop for Ssh {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}
/// Interrupts a pending response on this session only.
pub struct Interrupt(Weak<Mutex<Child>>);
impl Interrupt {
    pub fn stop(&self) {
        if let Some(child) = self.0.upgrade() {
            let _ = child.lock().unwrap().kill();
        }
    }
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn start(
    hosts: &Hosts,
    role: Role,
    jump: bool,
    batch: bool,
    identity: Option<&Path>,
    prompt: &dyn Prompt,
) -> Result<Ssh> {
    let (host, port) = hosts.endpoint(role);
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-T",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ConnectTimeout=12",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
    ]);
    if let Some(config) = &hosts.ssh_config {
        cmd.arg("-F").arg(config);
    }
    if let Some(key) = identity.filter(|p| p.is_file()) {
        cmd.arg("-i").arg(key).args(["-o", "IdentitiesOnly=no"]);
    }
    if let Some(port) = port {
        cmd.arg("-p").arg(port.to_string());
    }
    if batch {
        cmd.args(["-o", "BatchMode=yes"]);
    }
    if jump {
        let (h, p) = hosts.endpoint(role.other());
        let target = if let Some(p) = p {
            format!("{h}:{p}")
        } else {
            h.to_owned()
        };
        cmd.arg("-J").arg(target);
    }

    let (tx, rx) = mpsc::channel();
    let use_askpass = prompt.use_askpass() && !batch;
    let _bridge = if use_askpass {
        let askpass_bin = env::var_os(ASKPASS_BIN_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| env::current_exe().unwrap_or_default());
        let bridge = AskpassBridge::start(tx.clone())?;
        cmd.arg("-o")
            .arg("NumberOfPasswordPrompts=2")
            .env("SSH_ASKPASS", askpass_bin)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "vpn-access")
            .env(ASKPASS_ADDR_ENV, bridge.addr.to_string())
            .env(ASKPASS_SECRET_ENV, &bridge.secret);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Detach ssh from controlling TTY so OpenSSH always uses SSH_ASKPASS.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        Some(bridge)
    } else {
        None
    };

    let script = quote(&SESSION.replace("@NODE_IMAGE@", vpn_domain::deployment::IMAGE));
    let shell = format!("if [ \"$(id -u)\" = 0 ]; then exec sh -c {script}; else exec sudo -S -p 'VPN-ACCESS SUDO\n' -- sh -c {script}; fi");
    let mut child = cmd
        .arg("--")
        .arg(host)
        .arg(shell)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Start OpenSSH")?;
    let mut input = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_tx = tx.clone();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("VPN-ACCESS SUDO") {
                let _ = err_tx.send(SessionEvent::Password);
            } else if use_askpass {
                let _ = err_tx.send(SessionEvent::StderrLine(line));
            } else {
                eprintln!("{line}");
            }
        }
    });
    thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        let mut line = String::new();
        let _ = r.read_line(&mut line);
        let _ = tx.send(SessionEvent::Ready(r, line));
    });
    let mut attempts = 0;
    let mut stderr_tail: Vec<String> = Vec::new();
    let ready = (|| -> Result<_> {
        loop {
            match rx
                .recv_timeout(Duration::from_secs(if batch { 35 } else { 180 }))
                .context("SSH login timed out")?
            {
                SessionEvent::StderrLine(line) => {
                    if stderr_tail.len() >= 20 {
                        stderr_tail.remove(0);
                    }
                    stderr_tail.push(line);
                }
                SessionEvent::Ready(r, s) => {
                    if s.trim() != "VPN-ACCESS/2 READY" {
                        if stderr_tail.is_empty() {
                            bail!("SSH session for {role} did not start");
                        }
                        bail!(
                            "SSH session for {role} did not start: {}",
                            stderr_tail.join(" | ")
                        );
                    }
                    return Ok(r);
                }
                SessionEvent::Password => {
                    ensure!(
                        !batch && attempts < 3,
                        "Administrator authentication required for {role}"
                    );
                    attempts += 1;
                    let decision = prompt.ask(AuthRequest {
                        role,
                        host: host.to_owned(),
                        kind: AuthKind::Sudo,
                        fingerprint: None,
                        raw_prompt: format!("sudo ({role} · {host})"),
                    })?;
                    match decision {
                        AuthDecision::Secret(pass) => {
                            input.write_all(pass.as_bytes())?;
                            input.write_all(b"\n")?;
                            input.flush()?;
                        }
                        AuthDecision::Cancel | AuthDecision::TrustHost(false) => {
                            return Err(AuthCancelled.into());
                        }
                        AuthDecision::TrustHost(true) => {
                            bail!("Unexpected host-key decision for sudo prompt");
                        }
                    }
                }
                SessionEvent::Askpass { raw, reply } => {
                    let (kind, fingerprint) = classify_askpass_prompt(&raw);
                    let decision = prompt.ask(AuthRequest {
                        role,
                        host: host.to_owned(),
                        kind,
                        fingerprint,
                        raw_prompt: raw,
                    });
                    match decision {
                        Ok(AuthDecision::Secret(secret)) => {
                            let _ = reply.send(Some(secret));
                        }
                        Ok(AuthDecision::TrustHost(true)) => {
                            let _ = reply.send(Some(Zeroizing::new("yes".to_owned())));
                        }
                        Ok(AuthDecision::TrustHost(false)) | Ok(AuthDecision::Cancel) => {
                            let _ = reply.send(None);
                            return Err(AuthCancelled.into());
                        }
                        Err(err) => {
                            let _ = reply.send(None);
                            return Err(err);
                        }
                    }
                }
            }
        }
    })();
    match ready {
        Ok(out) => Ok(Ssh {
            role,
            child: Arc::new(Mutex::new(child)),
            input,
            out,
        }),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(e)
        }
    }
}
impl Ssh {
    pub fn interrupt(&self) -> Interrupt {
        Interrupt(Arc::downgrade(&self.child))
    }
    pub fn connect(hosts: &Hosts, role: Role, batch: bool) -> Result<Self> {
        Self::connect_with_prompt(hosts, role, batch, None, &TerminalPrompt)
    }
    pub fn connect_with_prompt(
        hosts: &Hosts,
        role: Role,
        batch: bool,
        identity: Option<&Path>,
        prompt: &dyn Prompt,
    ) -> Result<Self> {
        hosts.validate()?;
        match start(hosts, role, false, batch, identity, prompt) {
            Ok(c) => Ok(c),
            Err(error) if prompt_cancelled(&error) => Err(error),
            Err(direct) => start(hosts, role, true, batch, identity, prompt).with_context(|| {
                format!(
                    "SSH to {role} failed directly ({direct}) and through {}",
                    role.other()
                )
            }),
        }
    }
    fn reply(&mut self, op: &str) -> Result<Vec<u8>> {
        self.input.flush()?;
        let mut reply = String::new();
        if self.out.read_line(&mut reply)? == 0 {
            return Err(
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "Lost SSH session").into(),
            );
        }
        let (rc, size) = reply
            .trim()
            .split_once(' ')
            .context("Invalid SSH operation response")?;
        let size: usize = size.trim().parse()?;
        ensure!(size <= 32 << 20, "Remote response is too large");
        let mut data = vec![0; size];
        self.out.read_exact(&mut data)?;
        if rc == "64" {
            return Err(UnsupportedOperation(op.to_owned()).into());
        }
        if rc != "0" {
            bail!("Server {} could not complete {op} (exit {rc})", self.role)
        }
        Ok(data)
    }
    pub fn call(&mut self, op: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        writeln!(self.input, "{op} {}", bytes.len())?;
        self.input.write_all(bytes)?;
        self.reply(op)
    }
    pub fn json<T: DeserializeOwned>(&mut self, op: &str, bytes: &[u8]) -> Result<T> {
        serde_json::from_slice(&self.call(op, bytes)?)
            .with_context(|| format!("Invalid {op} response from {}", self.role))
    }
    pub fn file(&mut self, op: &str, path: &Path) -> Result<()> {
        self.file_with_progress(op, path, |_, _| {})
    }
    pub fn file_with_progress(
        &mut self,
        op: &str,
        path: &Path,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let mut file = File::open(path)?;
        let n = file.metadata()?.len();
        ensure!(n <= 512 << 20, "Image archive is too large");
        writeln!(self.input, "{op} {n}")?;
        let mut buf = [0; 64 * 1024];
        let mut sent = 0;
        progress(sent, n);
        loop {
            let size = match file.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if size == 0 {
                break;
            }
            ensure!(sent + size as u64 <= n, "Input size changed");
            self.input.write_all(&buf[..size])?;
            sent += size as u64;
            progress(sent, n);
        }
        ensure!(sent == n, "Input size changed");
        self.reply(op)?;
        Ok(())
    }
}
/// An operator dismissed the credential reader. Trying the jump host would
/// immediately reopen the same password prompt.
pub fn prompt_cancelled(error: &anyhow::Error) -> bool {
    if error.chain().any(|cause| cause.is::<AuthCancelled>()) {
        return true;
    }
    error.downcast_ref::<std::io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            std::io::ErrorKind::Interrupted | std::io::ErrorKind::UnexpectedEof
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_askpass_prompts() {
        let hk = "The authenticity of host '203.0.113.10 (203.0.113.10)' can't be established.\nED25519 key fingerprint is SHA256:abc123XYZ.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?";
        assert_eq!(
            classify_askpass_prompt(hk),
            (AuthKind::HostKey, Some("SHA256:abc123XYZ".into()))
        );
        assert_eq!(
            classify_askpass_prompt("Enter passphrase for key '/Users/a/.ssh/id_ed25519':"),
            (AuthKind::Passphrase, None)
        );
        assert_eq!(
            classify_askpass_prompt("root@203.0.113.10's password:"),
            (AuthKind::Password, None)
        );
    }

    #[test]
    fn ensures_app_key_with_private_permissions() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("state"));
        assert!(existing_app_key(&store).is_none());
        let (path1, pub1) = ensure_app_key(&store).unwrap();
        assert!(path1.is_file());
        assert!(pub1.starts_with("ssh-ed25519 "));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path1).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let (path2, pub2) = ensure_app_key(&store).unwrap();
        assert_eq!(path1, path2);
        assert_eq!(pub1, pub2);
        assert_eq!(existing_app_key(&store), Some(path1));
    }

    #[cfg(unix)]
    #[test]
    fn session_script_install_key_is_valid_and_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let script_path = tmp.path().join("session.sh");
        fs::write(&script_path, SESSION).unwrap();
        let syntax = Command::new("sh")
            .arg("-n")
            .arg(&script_path)
            .status()
            .unwrap();
        assert!(syntax.success());

        let fake_home = tmp.path().join("home");
        fs::create_dir(&fake_home).unwrap();
        let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKeyMaterial vpn-access\n";
        let run_for = |home: &Path, sudo_user: Option<&str>, payload: &[u8]| {
            let mut cmd = Command::new("sh");
            cmd.arg(&script_path)
                .env("HOME", home)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            match sudo_user {
                Some(user) => cmd.env("SUDO_USER", user),
                None => cmd.env_remove("SUDO_USER"),
            };
            let mut child = cmd.spawn().unwrap();
            {
                let mut stdin = child.stdin.take().unwrap();
                writeln!(stdin, "install-key {}", payload.len()).unwrap();
                stdin.write_all(payload).unwrap();
            }
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        };
        let reply_tokens = |out: &str| -> Vec<String> {
            out.lines()
                .nth(1)
                .unwrap_or("")
                .split_whitespace()
                .map(ToOwned::to_owned)
                .collect()
        };
        let first = run_for(&fake_home, None, key.as_bytes());
        assert_eq!(reply_tokens(&first), vec!["0", "0"]);
        let second = run_for(&fake_home, None, key.as_bytes());
        assert_eq!(reply_tokens(&second), vec!["0", "0"]);
        let auth = fs::read_to_string(fake_home.join(".ssh/authorized_keys")).unwrap();
        assert_eq!(auth.lines().count(), 1);
        assert_eq!(auth, key);

        let bad = run_for(&fake_home, None, b"ssh-ed25519 bad\nsecond-line\n");
        assert_eq!(reply_tokens(&bad), vec!["2", "0"]);

        let sudo_fallback_home = tmp.path().join("sudo-fallback-home");
        fs::create_dir(&sudo_fallback_home).unwrap();
        let missing_sudo = run_for(
            &sudo_fallback_home,
            Some("vpn-access-no-such-user"),
            key.as_bytes(),
        );
        assert_eq!(reply_tokens(&missing_sudo), vec!["1", "0"]);
        assert!(!sudo_fallback_home.join(".ssh").exists());
    }

    #[cfg(unix)]
    #[test]
    fn askpass_and_sudo_prompt_flow_handles_trust_password_and_cancel() {
        use std::os::unix::fs::PermissionsExt;

        struct ScriptedPrompt {
            cancel_on_password: bool,
            seen: Mutex<Vec<AuthKind>>,
        }
        impl Prompt for ScriptedPrompt {
            fn use_askpass(&self) -> bool {
                true
            }
            fn ask(&self, request: AuthRequest) -> Result<AuthDecision> {
                self.seen.lock().unwrap().push(request.kind);
                match request.kind {
                    AuthKind::HostKey => Ok(AuthDecision::TrustHost(true)),
                    AuthKind::Password => {
                        if self.cancel_on_password {
                            Ok(AuthDecision::Cancel)
                        } else {
                            Ok(AuthDecision::Secret(Zeroizing::new("ssh-secret".into())))
                        }
                    }
                    AuthKind::Sudo => {
                        Ok(AuthDecision::Secret(Zeroizing::new("sudo-secret".into())))
                    }
                    AuthKind::Passphrase => Ok(AuthDecision::Cancel),
                }
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let askpass_script = bin.join("askpass.py");
        fs::write(
            &askpass_script,
            r#"#!/usr/bin/env python3
import json, os, socket, sys
prompt = sys.argv[1] if len(sys.argv) > 1 else ""
host, port = os.environ["TVPN_ASKPASS_ADDR"].rsplit(":", 1)
with socket.create_connection((host, int(port)), timeout=5) as s:
    s.sendall((json.dumps({"secret": os.environ["TVPN_ASKPASS_SECRET"], "prompt": prompt}) + "\n").encode())
    line = s.makefile("r").readline()
resp = json.loads(line)
if not resp["ok"]:
    sys.exit(1)
sys.stdout.write(resp["value"] + "\n")
"#,
        )
        .unwrap();
        fs::set_permissions(&askpass_script, fs::Permissions::from_mode(0o755)).unwrap();

        let ssh_script = bin.join("ssh");
        fs::write(
            &ssh_script,
            r#"#!/usr/bin/env python3
import os, subprocess, sys
assert os.environ.get("SSH_ASKPASS_REQUIRE") == "force"
ask = os.environ["SSH_ASKPASS"]
r1 = subprocess.run([ask, "Are you sure you want to continue connecting (yes/no/[fingerprint])? SHA256:testfp"], capture_output=True, text=True)
if r1.returncode != 0 or r1.stdout.strip() != "yes":
    sys.exit(255)
r2 = subprocess.run([ask, "root@192.0.2.1's password:"], capture_output=True, text=True)
if r2.returncode != 0 or r2.stdout.strip() != "ssh-secret":
    sys.exit(255)
sys.stderr.write("VPN-ACCESS SUDO\n")
sys.stderr.flush()
sudo_pw = sys.stdin.readline().strip()
if sudo_pw != "sudo-secret":
    sys.exit(1)
sys.stdout.write("VPN-ACCESS/2 READY\n")
sys.stdout.flush()
"#,
        )
        .unwrap();
        fs::set_permissions(&ssh_script, fs::Permissions::from_mode(0o755)).unwrap();

        let _guard = TestEnvGuard::set(&[
            (
                "PATH",
                format!("{}:{}", bin.display(), env::var("PATH").unwrap()),
            ),
            (ASKPASS_BIN_ENV, askpass_script.display().to_string()),
        ]);

        let hosts = Hosts {
            a: "192.0.2.1".into(),
            b: "192.0.2.2".into(),
            ..Default::default()
        };

        let ok_prompt = ScriptedPrompt {
            cancel_on_password: false,
            seen: Mutex::new(Vec::new()),
        };
        let session = Ssh::connect_with_prompt(&hosts, Role::A, false, None, &ok_prompt).unwrap();
        drop(session);
        assert_eq!(
            *ok_prompt.seen.lock().unwrap(),
            vec![AuthKind::HostKey, AuthKind::Password, AuthKind::Sudo]
        );

        let cancel_prompt = ScriptedPrompt {
            cancel_on_password: true,
            seen: Mutex::new(Vec::new()),
        };
        let err = Ssh::connect_with_prompt(&hosts, Role::A, false, None, &cancel_prompt)
            .err()
            .unwrap();
        assert!(prompt_cancelled(&err));
        assert_eq!(
            *cancel_prompt.seen.lock().unwrap(),
            vec![AuthKind::HostKey, AuthKind::Password]
        );
    }

    #[cfg(unix)]
    struct TestEnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);
    #[cfg(unix)]
    impl TestEnvGuard {
        fn set(vars: &[(&'static str, String)]) -> Self {
            let mut prev = Vec::new();
            for (k, v) in vars {
                prev.push((*k, env::var_os(k)));
                unsafe { env::set_var(k, v) };
            }
            Self(prev)
        }
    }
    #[cfg(unix)]
    impl Drop for TestEnvGuard {
        fn drop(&mut self) {
            for (k, v) in self.0.drain(..) {
                match v {
                    Some(val) => unsafe { env::set_var(k, val) },
                    None => unsafe { env::remove_var(k) },
                }
            }
        }
    }
}
