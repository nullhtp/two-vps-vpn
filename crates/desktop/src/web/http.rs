use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn query_param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        let raw = self.header("cookie")?;
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == name {
                    return Some(v.trim());
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: &'static str,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn new(status: u16, reason: &'static str, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status,
            reason,
            headers: vec![
                ("Content-Type".into(), content_type.into()),
                ("X-Content-Type-Options".into(), "nosniff".into()),
                ("Cache-Control".into(), "no-store".into()),
                ("X-Frame-Options".into(), "DENY".into()),
            ],
            body,
        }
    }

    pub fn json(status: u16, value: &impl Serialize) -> Self {
        let reason = status_reason(status);
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Self::new(status, reason, "application/json; charset=utf-8", body)
    }

    pub fn text(status: u16, content_type: &str, text: impl Into<Vec<u8>>) -> Self {
        Self::new(status, status_reason(status), content_type, text.into())
    }

    pub fn redirect(location: &str) -> Self {
        let mut resp = Self::new(302, "Found", "text/plain; charset=utf-8", Vec::new());
        resp.headers.push(("Location".into(), location.into()));
        resp
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn write_to(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let mut head = format!("HTTP/1.1 {} {}\r\n", self.status, self.reason);
        for (k, v) in &self.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.body.len()
        ));
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}

pub enum HandlerOutput {
    Response(HttpResponse),
    Sse(Box<dyn FnOnce(SseStream) + Send>),
}

pub struct SseStream {
    stream: TcpStream,
}

impl SseStream {
    pub fn start(mut stream: TcpStream, extra_headers: &[(&str, &str)]) -> std::io::Result<Self> {
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: text/event-stream; charset=utf-8\r\n\
             Cache-Control: no-store\r\n\
             X-Content-Type-Options: nosniff\r\n\
             X-Frame-Options: DENY\r\n\
             Connection: close\r\n",
        );
        for (k, v) in extra_headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        stream.flush()?;
        Ok(Self { stream })
    }

    pub fn send_event(&mut self, event: &str, data: &str) -> std::io::Result<()> {
        let mut msg = format!("event: {event}\n");
        for line in data.lines() {
            msg.push_str(&format!("data: {line}\n"));
        }
        if data.is_empty() {
            msg.push_str("data: {}\n");
        }
        msg.push('\n');
        self.stream.write_all(msg.as_bytes())?;
        self.stream.flush()
    }

    pub fn send_comment(&mut self, comment: &str) -> std::io::Result<()> {
        let msg = format!(": {comment}\n\n");
        self.stream.write_all(msg.as_bytes())?;
        self.stream.flush()
    }
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

pub fn read_request(stream: &mut TcpStream) -> Result<HttpRequest> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    let read_bytes = reader.by_ref().take(8192).read_line(&mut request_line)?;
    ensure!(read_bytes > 0, "Empty HTTP request");
    let mut parts = request_line
        .trim_end_matches(['\r', '\n'])
        .split_whitespace();
    let method = parts
        .next()
        .context("Missing HTTP method")?
        .to_ascii_uppercase();
    let target = parts.next().context("Missing HTTP target")?;
    let _version = parts.next().context("Missing HTTP version")?;

    let (raw_path, raw_query) = target.split_once('?').unwrap_or((target, ""));
    let query: Vec<(String, String)> = url::form_urlencoded::parse(raw_query.as_bytes())
        .into_owned()
        .collect();

    let mut headers = BTreeMap::new();
    let mut header_bytes = 0usize;
    loop {
        let mut line = String::new();
        let n = reader.by_ref().take(8192).read_line(&mut line)?;
        ensure!(n > 0, "Unexpected EOF in HTTP headers");
        header_bytes += n;
        ensure!(header_bytes <= MAX_HEADER_BYTES, "HTTP headers too large");
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        } else {
            bail!("Malformed HTTP header");
        }
    }

    if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        bail!("Chunked request bodies are not supported");
    }

    let content_len = headers
        .get("content-length")
        .map(|s| s.parse::<usize>())
        .transpose()
        .context("Invalid Content-Length")?
        .unwrap_or(0);
    ensure!(content_len <= MAX_BODY_BYTES, "Request body too large");
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body)?;
    }

    Ok(HttpRequest {
        method,
        path: raw_path.to_owned(),
        query,
        headers,
        body,
    })
}

pub fn serve<F>(
    port: Option<u16>,
    shutdown: Arc<AtomicBool>,
    handler: Arc<F>,
) -> Result<(SocketAddr, thread::JoinHandle<()>)>
where
    F: Fn(HttpRequest) -> HandlerOutput + Send + Sync + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0)))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let handle = thread::spawn(move || {
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let handler = Arc::clone(&handler);
                    thread::spawn(move || {
                        let _ = stream.set_nonblocking(false);
                        let req = match read_request(&mut stream) {
                            Ok(r) => r,
                            Err(_) => {
                                let _ = HttpResponse::text(400, "text/plain", "Bad Request")
                                    .write_to(&mut stream);
                                return;
                            }
                        };
                        match handler(req) {
                            HandlerOutput::Response(resp) => {
                                let _ = resp.write_to(&mut stream);
                            }
                            HandlerOutput::Sse(sse_fn) => {
                                if let Ok(sse) = SseStream::start(stream, &[]) {
                                    sse_fn(sse);
                                }
                            }
                        }
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
    });
    Ok((addr, handle))
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
