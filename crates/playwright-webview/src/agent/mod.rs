//! The automation agent: loopback WebSocket server, Playwright object model, command handlers.
// Until a backend exists for the target, the agent is compiled but unused there.
#![cfg_attr(not(all(target_os = "linux", feature = "webkitgtk")), allow(dead_code, unused_imports))]

pub(crate) mod conn;
mod handlers;
mod keys;
pub(crate) mod model;
mod page;
pub mod ui;
mod ws;

use crate::{ENV_ENDPOINT_FILE, ENV_PORT, Error, Handle};
use std::collections::VecDeque;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use ui::{BackendEvent, Ui};

static ATTACHED: AtomicBool = AtomicBool::new(false);

/// The in-page script, built from `injected/` and embedded at compile time.
pub const INJECTED: &str = include_str!("../../assets/injected.min.js");

#[derive(Debug, Clone, Default)]
pub struct PageState {
    pub url: String,
    pub dcl: bool,
    pub load: bool,
    /// Incremented on every committed main-frame document.
    pub nav_seq: u64,
    /// `nav_seq + 1` when the main-world helper is installed and listening for this document; 0 when not.
    pub main_ready: u64,
    pub last_nav_error: Option<String>,
    pub closed: bool,
    pub crashed: bool,
    pub viewport: (i32, i32),
    pub dialogs: VecDeque<u64>,
}

/// State shared by the UI thread and the server threads.
pub struct Shared {
    pub ui: Ui,
    pub token: String,
    pub engine_name: &'static str,
    pub engine_version: String,
    pub state: Mutex<PageState>,
    pub cv: Condvar,
    pub conn: Mutex<Option<conn::ConnHandle>>,
    pub next_id: AtomicU64,
    /// Files created by BrowserContext.createTempFiles, by WritableStream guid.
    pub temp_files: Mutex<std::collections::HashMap<String, std::path::PathBuf>>,
}

impl Shared {
    /// Called by backends on the UI thread.
    pub fn on_backend_event(&self, ev: BackendEvent) {
        let mut out: Vec<String> = Vec::new();
        {
            let mut st = self.state.lock().unwrap();
            match ev {
                BackendEvent::Committed { url } => {
                    st.url = url.clone();
                    st.nav_seq += 1;
                    st.last_nav_error = None;
                    if st.load {
                        out.push(model::event(model::FRAME, "loadstate", r#"{"remove":"load"}"#));
                    }
                    if st.dcl {
                        out.push(model::event(model::FRAME, "loadstate", r#"{"remove":"domcontentloaded"}"#));
                    }
                    st.dcl = false;
                    st.load = false;
                    out.push(model::event(
                        model::FRAME,
                        "navigated",
                        &format!(r#"{{"url":{},"name":"","newDocument":{{}}}}"#, model::js(&url)),
                    ));
                }
                BackendEvent::DomContentLoaded => {
                    if !st.dcl {
                        st.dcl = true;
                        out.push(model::event(model::FRAME, "loadstate", r#"{"add":"domcontentloaded"}"#));
                    }
                }
                BackendEvent::Load => {
                    if !st.dcl {
                        st.dcl = true;
                        out.push(model::event(model::FRAME, "loadstate", r#"{"add":"domcontentloaded"}"#));
                    }
                    if !st.load {
                        st.load = true;
                        out.push(model::event(model::FRAME, "loadstate", r#"{"add":"load"}"#));
                    }
                }
                BackendEvent::NavigationFailed { url, error } => {
                    st.last_nav_error = Some(error.clone());
                    st.nav_seq += 1;
                    out.push(model::event(
                        model::FRAME,
                        "navigated",
                        &format!(r#"{{"url":{},"name":"","error":{}}}"#, model::js(&url), model::js(&error)),
                    ));
                }
                BackendEvent::Page(json) => {
                    if let Some(m) = model::page_event_to_protocol(&json, &self.next_id) {
                        out.extend(m);
                    }
                }
                BackendEvent::Dialog { kind, message, default_value } => {
                    let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                    st.dialogs.push_back(id);
                    out.extend(model::dialog_messages(id, kind, &message, &default_value));
                }
                BackendEvent::Closed => {
                    st.closed = true;
                    out.push(model::event(model::PAGE, "close", "{}"));
                }
                BackendEvent::Crashed => {
                    st.crashed = true;
                    out.push(model::event(model::PAGE, "crash", "{}"));
                }
            }
            if !out.is_empty()
                && let Some(c) = self.conn.lock().unwrap().as_ref().filter(|c| c.ready.load(Ordering::SeqCst))
            {
                for m in out {
                    c.send(m.into_bytes());
                }
            }
        }
        self.cv.notify_all();
    }
}

/// Starts the server for an already-created backend. Called on the UI thread by backends.
pub fn start(
    ui: Ui,
    engine_name: &'static str,
    engine_version: String,
    initial: PageState,
    install: impl FnOnce(Arc<Shared>),
) -> Result<Handle, Error> {
    if ATTACHED.swap(true, Ordering::SeqCst) {
        return Err(Error::AlreadyAttached);
    }
    let port: u16 = std::env::var(ENV_PORT).ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
        ATTACHED.store(false, Ordering::SeqCst);
        Error::Bind(e)
    })?;
    let addr = listener.local_addr().map_err(Error::Bind)?;
    let token = new_token();
    let shared = Arc::new(Shared {
        ui,
        token: token.clone(),
        engine_name,
        engine_version,
        state: Mutex::new(initial),
        cv: Condvar::new(),
        conn: Mutex::new(None),
        next_id: AtomicU64::new(1),
        temp_files: Mutex::new(Default::default()),
    });
    install(shared.clone());
    let endpoint = format!("ws://127.0.0.1:{}/{}", addr.port(), token);
    let line = format!("PLAYWRIGHT_WEBVIEW_ENDPOINT={endpoint}");
    if let Ok(path) = std::env::var(ENV_ENDPOINT_FILE)
        && !path.is_empty()
    {
        std::fs::write(&path, format!("{line}\n")).map_err(Error::EndpointFile)?;
    }
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    std::thread::Builder::new().name("playwright-webview".into()).spawn(move || conn::serve(listener, shared)).map_err(Error::Bind)?;
    Ok(Handle { endpoint: Some(endpoint) })
}

fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("playwright-webview: no OS randomness");
    let mut s = String::with_capacity(32);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_is_random_hex() {
        let a = super::new_token();
        let b = super::new_token();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
