use anyhow::{bail, ensure, Context, Result};
use serde::de::DeserializeOwned;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{mpsc, Arc, Mutex, Weak},
    thread,
    time::Duration,
};
use vpn_domain::{Hosts, Role};

const SESSION: &str = include_str!("../resources/session.sh");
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
fn start(hosts: &Hosts, role: Role, jump: bool, batch: bool) -> Result<Ssh> {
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
    let script = quote(&SESSION.replace("@NODE_IMAGE@", vpn_domain::deployment::IMAGE));
    let shell=format!("if [ \"$(id -u)\" = 0 ]; then exec sh -c {script}; else exec sudo -S -p 'VPN-ACCESS SUDO\n' -- sh -c {script}; fi");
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
    enum Event {
        Password,
        Ready(BufReader<ChildStdout>, String),
    }
    let (tx, rx) = mpsc::channel();
    let err_tx = tx.clone();
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("VPN-ACCESS SUDO") {
                let _ = err_tx.send(Event::Password);
            } else {
                eprintln!("{line}");
            }
        }
    });
    thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        let mut line = String::new();
        let _ = r.read_line(&mut line);
        let _ = tx.send(Event::Ready(r, line));
    });
    let mut attempts = 0;
    let ready = (|| -> Result<_> {
        loop {
            match rx
                .recv_timeout(Duration::from_secs(if batch { 35 } else { 180 }))
                .context("SSH login timed out")?
            {
                Event::Ready(r, s) => {
                    ensure!(
                        s.trim() == "VPN-ACCESS/2 READY",
                        "SSH session for {role} did not start"
                    );
                    return Ok(r);
                }
                Event::Password => {
                    ensure!(
                        !batch && attempts < 3,
                        "Administrator authentication required for {role}"
                    );
                    attempts += 1;
                    let pass = zeroize::Zeroizing::new(rpassword::prompt_password(format!(
                        "sudo ({role} · {host}): "
                    ))?);
                    input.write_all(pass.as_bytes())?;
                    input.write_all(b"\n")?;
                    input.flush()?;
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
        hosts.validate()?;
        match start(hosts, role, false, batch) {
            Ok(c) => Ok(c),
            Err(error) if prompt_cancelled(&error) => Err(error),
            Err(direct) => start(hosts, role, true, batch).with_context(|| {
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
        self.out.read_line(&mut reply)?;
        let (rc, size) = reply.trim().split_once(' ').context("Lost SSH session")?;
        let size: usize = size.trim().parse()?;
        ensure!(size <= 32 << 20, "Remote response is too large");
        let mut data = vec![0; size];
        self.out.read_exact(&mut data)?;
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
    error.downcast_ref::<std::io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            std::io::ErrorKind::Interrupted | std::io::ErrorKind::UnexpectedEof
        )
    })
}
