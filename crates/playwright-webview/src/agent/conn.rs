//! Connection handling: upgrade, token and version checks, message loop, writer thread.

use super::{Shared, handlers, model, ws};
use playwright_webview_protocol::PLAYWRIGHT_MAJOR_MINOR;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::io::{BufReader, BufWriter};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;

static CONN_IDS: AtomicU64 = AtomicU64::new(1);

enum Out {
    Text(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

/// Sends messages to the connected client through its writer thread.
#[derive(Clone)]
pub struct ConnHandle {
    id: u64,
    tx: mpsc::Sender<Out>,
    /// Set once the initial objects were sent; events before that would reference unknown objects.
    pub ready: Arc<std::sync::atomic::AtomicBool>,
}

impl ConnHandle {
    pub fn send(&self, msg: Vec<u8>) {
        if debug() {
            eprintln!("[pwwv] > {}", String::from_utf8_lossy(&msg[..msg.len().min(300)]));
        }
        let _ = self.tx.send(Out::Text(msg));
    }
}

/// `PLAYWRIGHT_WEBVIEW_DEBUG=1` traces protocol messages to stderr.
pub fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PLAYWRIGHT_WEBVIEW_DEBUG").as_deref() == Ok("1"))
}

/// `PLAYWRIGHT_WEBVIEW_TIMING=1` prints, per command, the total time from receiving the message to
/// queuing the reply and the part spent waiting for the UI thread and webview. Used by scripts/bench.sh.
pub fn timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PLAYWRIGHT_WEBVIEW_TIMING").as_deref() == Ok("1"))
}

/// Handles one command and sends its reply, timing it when [`timing`] is on.
fn run_command(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming, received: Instant) {
    if timing() {
        super::ui::take_waited();
    }
    let reply = handlers::handle(shared, conn, msg);
    send_reply(conn, msg.id_json(), reply);
    if timing() {
        let waited = super::ui::take_waited();
        let total = received.elapsed();
        eprintln!("[pwwv] timing {} total_us={} webview_us={}", msg.method, total.as_micros(), waited.as_micros());
    }
}

/// One incoming protocol message.
#[derive(Deserialize)]
pub struct Incoming {
    /// Raw JSON of the message id. Clients send numbers or strings; it is echoed back unchanged.
    #[serde(default)]
    pub id: Option<Box<RawValue>>,
    #[serde(default)]
    pub guid: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub params: Option<Box<RawValue>>,
    #[serde(default)]
    pub metadata: Option<Metadata>,
}

#[derive(Deserialize, Default)]
pub struct Metadata {
    #[serde(default)]
    pub timeout: Option<f64>,
}

impl Incoming {
    /// The id as raw JSON, for the reply.
    pub fn id_json(&self) -> &str {
        self.id.as_deref().map(RawValue::get).unwrap_or("0")
    }

    pub fn params(&self) -> &str {
        self.params.as_deref().map(RawValue::get).unwrap_or("{}")
    }

    /// Deadline from the call's timeout (`0` or missing means no timeout).
    pub fn deadline(&self) -> Option<Instant> {
        let t = self.timeout_ms();
        (t > 0.0).then(|| Instant::now() + Duration::from_millis(t as u64))
    }

    pub fn timeout_ms(&self) -> f64 {
        self.metadata.as_ref().and_then(|m| m.timeout).unwrap_or(0.0)
    }
}

/// Accept loop. Runs on the agent's listener thread.
pub fn serve(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = shared.clone();
        let _ = std::thread::Builder::new().name("playwright-webview-conn".into()).spawn(move || {
            let _ = handle_connection(stream, shared);
        });
    }
}

fn handle_connection(stream: TcpStream, shared: Arc<Shared>) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let busy = shared.conn.lock().unwrap().is_some();
    let token = shared.token.clone();
    // The callback signature is fixed by tungstenite.
    #[allow(clippy::result_large_err)]
    let check = move |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let path = req.uri().path().trim_start_matches('/');
        if !ws::ct_eq(path.as_bytes(), token.as_bytes()) {
            return Err(error_response(StatusCode::UNAUTHORIZED, "playwright-webview: wrong or missing token in the endpoint URL"));
        }
        let ua = req.headers().get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
        if let Some(msg) = version_mismatch(ua) {
            return Err(error_response(StatusCode::PRECONDITION_REQUIRED, &msg));
        }
        if busy {
            return Err(error_response(
                StatusCode::CONFLICT,
                "playwright-webview: another Playwright client is already connected to this app",
            ));
        }
        Ok(resp)
    };
    let hs = tungstenite::accept_hdr(stream.try_clone()?, check);
    let ws_conn = match hs {
        Ok(w) => w,
        Err(_) => return Ok(()),
    };
    drop(ws_conn);

    let (tx, rx) = mpsc::channel::<Out>();
    let handle = ConnHandle { id: CONN_IDS.fetch_add(1, Ordering::Relaxed), tx, ready: Arc::default() };
    {
        let mut slot = shared.conn.lock().unwrap();
        if slot.is_some() {
            return Ok(());
        }
        *slot = Some(handle.clone());
    }
    let wstream = stream.try_clone()?;
    let writer = std::thread::Builder::new().name("playwright-webview-writer".into()).spawn(move || {
        let mut w = BufWriter::new(wstream);
        for m in rx {
            let r = match m {
                Out::Text(b) => ws::write_frame(&mut w, 0x1, &b),
                Out::Pong(b) => ws::write_frame(&mut w, 0xA, &b),
                Out::Close => {
                    let _ = ws::write_frame(&mut w, 0x8, &[]);
                    break;
                }
            };
            if r.is_err() {
                break;
            }
        }
    })?;

    let mut reader = BufReader::with_capacity(64 * 1024, stream.try_clone()?);
    let mut frames = ws::Reader::default();
    loop {
        match frames.read(&mut reader) {
            Ok(ws::Message::Text(b)) | Ok(ws::Message::Binary(b)) => {
                if debug() {
                    eprintln!("[pwwv] < {}", String::from_utf8_lossy(&b[..b.len().min(300)]));
                }
                dispatch(&shared, &handle, b)
            }
            Ok(ws::Message::Ping(p)) => {
                let _ = handle.tx.send(Out::Pong(p));
            }
            Ok(ws::Message::Close) | Err(_) => break,
        }
    }
    {
        let mut slot = shared.conn.lock().unwrap();
        if slot.as_ref().is_some_and(|c| c.id == handle.id) {
            *slot = None;
        }
    }
    let _ = handle.tx.send(Out::Close);
    drop(handle);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    let _ = writer.join();
    Ok(())
}

fn error_response(code: StatusCode, msg: &str) -> ErrorResponse {
    let mut r = ErrorResponse::new(Some(msg.to_string()));
    *r.status_mut() = code;
    r
}

/// Returns an error message when the client's Playwright major.minor differs from ours.
pub fn version_mismatch(user_agent: &str) -> Option<String> {
    let rest = user_agent.strip_prefix("Playwright/")?;
    let ver: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = ver.split('.');
    let (Some(major), Some(minor)) = (parts.next(), parts.next()) else { return None };
    let received = format!("{major}.{minor}");
    (received != PLAYWRIGHT_MAJOR_MINOR).then(|| {
        format!(
            "Playwright version mismatch:\n  - server version: v{PLAYWRIGHT_MAJOR_MINOR} (playwright-webview)\n  - client version: v{received}\n\n\
             playwright-webview {} supports Playwright {PLAYWRIGHT_MAJOR_MINOR}.x clients only.\n\
             Install a matching client, for example: npm i -D @playwright/test@{PLAYWRIGHT_MAJOR_MINOR}",
            env!("CARGO_PKG_VERSION")
        )
    })
}

fn dispatch(shared: &Arc<Shared>, conn: &ConnHandle, raw: Vec<u8>) {
    let received = Instant::now();
    let msg: Incoming = match serde_json::from_slice(&raw) {
        Ok(m) => m,
        Err(e) => {
            // The client sent something we cannot read. Answer if there is an id.
            let id = serde_json::from_slice::<serde_json::Value>(&raw).ok().and_then(|v| v.get("id").cloned());
            if let Some(id) = id {
                conn.send(model::error_message(&id.to_string(), &handlers::ProtoError::new(format!("malformed message: {e}"))));
            }
            return;
        }
    };
    match msg.method.as_str() {
        "__waitInfo__" | "__abort__" => return,
        "initialize" if msg.guid.is_empty() => {
            // A client that connects while the app is still loading its first document would have its
            // first command wiped out by that commit, so wait for it (bounded).
            let mut st = shared.state.lock().unwrap();
            if st.nav_seq == 0 && !st.closed {
                drop(st);
                let loading = shared.ui.get(|b| b.is_loading()).unwrap_or(false);
                st = shared.state.lock().unwrap();
                if loading {
                    st = shared.cv.wait_timeout_while(st, Duration::from_secs(10), |s| s.nav_seq == 0 && !s.closed).unwrap().0;
                }
            }
            // Under the state lock, so no backend event is lost or sent before its objects exist.
            for m in model::initial_objects(shared, &st) {
                conn.send(m.into_bytes());
            }
            conn.ready.store(true, Ordering::SeqCst);
            drop(st);
            conn.send(model::result_message(msg.id_json(), r#"{"playwright":{"guid":"Playwright"}}"#));
            return;
        }
        _ => {}
    }
    if handlers::is_inline(&msg) {
        run_command(shared, conn, &msg, received);
        return;
    }
    let shared = shared.clone();
    let conn = conn.clone();
    let _ = std::thread::Builder::new().name("playwright-webview-cmd".into()).spawn(move || {
        run_command(&shared, &conn, &msg, received);
    });
}

fn send_reply(conn: &ConnHandle, id: &str, reply: Result<String, handlers::ProtoError>) {
    if id == "0" {
        return;
    }
    match reply {
        Ok(result) => conn.send(model::result_message(id, &result)),
        Err(e) => conn.send(model::error_message(id, &e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_check() {
        let ok = format!("Playwright/{PLAYWRIGHT_MAJOR_MINOR}.3 (x64; ubuntu 24.04) node/22.0");
        assert!(version_mismatch(&ok).is_none());
        let bad = version_mismatch("Playwright/1.40.0 (x64) node/20").unwrap();
        assert!(bad.contains("client version: v1.40"), "{bad}");
        assert!(version_mismatch("curl/8.0").is_none());
    }

    #[test]
    fn incoming_parses() {
        let m: Incoming =
            serde_json::from_str(r#"{"id":3,"guid":"frame@1","method":"click","params":{"selector":"a"},"metadata":{"timeout":500}}"#)
                .unwrap();
        assert_eq!(m.id_json(), "3");
        let s: Incoming = serde_json::from_str(r#"{"id":"ab@2","guid":"Playwright","method":"initialize","params":{}}"#).unwrap();
        assert_eq!(s.id_json(), r#""ab@2""#);
        assert_eq!(m.params(), r#"{"selector":"a"}"#);
        assert_eq!(m.timeout_ms(), 500.0);
        assert!(m.deadline().is_some());
    }
}
