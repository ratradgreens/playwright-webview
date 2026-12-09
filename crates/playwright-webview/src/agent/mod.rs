//! The automation agent: Playwright object model, command handlers, and the connections that carry the
//! protocol (in-process for embedded use, a loopback WebSocket server for test clients).
//!
//! One [`Core`] is one browser with one context. Each attached webview is a page in it ([`Shared`]).
// Until a backend exists for the target, the agent is compiled but unused there.
#![cfg_attr(
    not(any(all(target_os = "linux", feature = "webkitgtk"), all(target_os = "android", feature = "android"))),
    allow(dead_code, unused_imports)
)]

pub(crate) mod conn;
pub(crate) mod context;
mod handlers;
mod keys;
pub(crate) mod model;
pub(crate) mod network;
mod page;
#[cfg(all(target_os = "linux", feature = "webkitgtk"))]
mod tls_gio;
pub mod ui;
#[cfg(feature = "automation")]
mod ws;

use crate::Error;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use ui::{BackendEvent, Ui};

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
    /// Announced to the connected client (its objects exist on the client side).
    pub announced: bool,
    /// Child frames, parents before children.
    pub frames: Vec<ChildFrame>,
    pub frame_seq: u64,
}

/// A frame below the main frame. `n` is its page-local number (guid `frame@<page>.<n>`); `key` is
/// the backend's name for it; `parent` is the parent's `n`, 0 for the main frame.
#[derive(Debug, Clone, Default)]
pub struct ChildFrame {
    pub n: u64,
    pub key: String,
    pub parent: u64,
    pub url: String,
    pub name: String,
    pub dcl: bool,
    pub load: bool,
    pub nav_seq: u64,
    /// Like `PageState::main_ready`, for this frame.
    pub main_ready: u64,
}

impl PageState {
    pub fn frame(&self, n: u64) -> Option<&ChildFrame> {
        self.frames.iter().find(|f| f.n == n)
    }

    /// Removes frame `key` (if `include_self`) and every frame below it; returns their numbers,
    /// children first.
    fn remove_frames_below(&mut self, key: &str, include_self: bool) -> Vec<u64> {
        let prefix = format!("{key}.");
        let mut gone: Vec<u64> =
            self.frames.iter().filter(|f| f.key.starts_with(&prefix) || include_self && f.key == key).map(|f| f.n).collect();
        self.frames.retain(|f| !gone.contains(&f.n));
        gone.reverse();
        gone
    }
}

#[derive(Default)]
pub struct InputState {
    pub x: f64,
    pub y: f64,
    pub modifiers: u32,
    pub buttons: Vec<ui::MouseButton>,
}

/// Creates a webview for `BrowserContext.newPage`. Called on a command thread (never the UI thread);
/// returns once the new webview is attached with [`Core::add_page`], with that page's id.
pub type NewPageFn = dyn Fn() -> Result<u64, String> + Send + Sync;

/// One browser context: every page, the connection, and context-wide state.
pub struct Core {
    pub conn: Mutex<Option<conn::ConnHandle>>,
    pub next_id: AtomicU64,
    page_seq: AtomicU64,
    /// Files created by BrowserContext.createTempFiles, by WritableStream guid.
    pub temp_files: Mutex<HashMap<String, std::path::PathBuf>>,
    /// Live pages in creation order. Guarded together with `conn` readiness for announcements.
    pub pages: Mutex<Vec<Arc<Shared>>>,
    pub pages_cv: Condvar,
    /// Engine name and version, from the first page (the compile target's engine until then).
    pub engine: Mutex<(&'static str, String)>,
    pub context: Mutex<context::ContextState>,
    pub new_page: Mutex<Option<Arc<NewPageFn>>>,
    /// Token for the WebSocket server (empty when it is not running).
    pub token: Mutex<String>,
    pub listening: AtomicBool,
    /// `APIRequestContext.fetch` responses until the client disposes of them, by fetch uid.
    pub fetches: Mutex<network::FetchStore>,
    /// The webview's `navigator.userAgent`, read once for `fetch`.
    pub user_agent: Mutex<Option<String>>,
}

impl Core {
    pub fn new() -> Arc<Core> {
        Arc::new(Core {
            conn: Mutex::new(None),
            next_id: AtomicU64::new(1),
            page_seq: AtomicU64::new(1),
            temp_files: Mutex::new(HashMap::new()),
            pages: Mutex::new(Vec::new()),
            pages_cv: Condvar::new(),
            engine: Mutex::new((default_engine(), String::new())),
            context: Mutex::new(Default::default()),
            new_page: Mutex::new(None),
            token: Mutex::new(String::new()),
            listening: AtomicBool::new(false),
            fetches: Mutex::new(HashMap::new()),
            user_agent: Mutex::new(None),
        })
    }

    /// The page with this id, if it is still open.
    pub fn page(&self, id: u64) -> Option<Arc<Shared>> {
        self.pages.lock().unwrap().iter().find(|p| p.id == id).cloned()
    }

    pub fn first_page(&self) -> Option<Arc<Shared>> {
        self.pages.lock().unwrap().first().cloned()
    }

    /// The connected client, when its initial objects were sent.
    pub fn ready_conn(&self) -> Option<conn::ConnHandle> {
        self.conn.lock().unwrap().as_ref().filter(|c| c.ready.load(Ordering::SeqCst)).cloned()
    }

    /// Registers a page for an already-created backend. Called on the UI thread by backends; `install`
    /// builds the backend and calls [`ui::set_backend`] on this thread before the page is announced.
    pub fn add_page(
        self: &Arc<Core>,
        mut ui: Ui,
        engine_name: &'static str,
        engine_version: String,
        initial: PageState,
        install: impl FnOnce(Arc<Shared>),
    ) -> Result<u64, Error> {
        let id = self.page_seq.fetch_add(1, Ordering::SeqCst);
        ui.page = id;
        {
            let mut e = self.engine.lock().unwrap();
            if e.1.is_empty() {
                *e = (engine_name, engine_version);
            }
        }
        let shared = Arc::new(Shared {
            id,
            core: self.clone(),
            ui,
            state: Mutex::new(initial),
            cv: Condvar::new(),
            input: Mutex::new(InputState::default()),
            page_guid: format!("page@{id}"),
            frame_guid: format!("frame@{id}"),
        });
        ui::INSTALLING.with(|c| c.set(id));
        install(shared.clone());
        ui::INSTALLING.with(|c| c.set(0));
        // Context-wide init scripts and bindings apply to every page.
        let scripts = self.context.lock().unwrap().page_scripts();
        if !scripts.is_empty() {
            shared.ui.run(move |b| {
                for (sid, src) in scripts {
                    b.add_init_script(sid, &src);
                }
            });
        }
        if !self.context.lock().unwrap().context_patterns_empty() {
            // On the UI thread: the init script only; there is no document to update yet.
            context::apply_routes(&shared, false);
        }
        let mut pages = self.pages.lock().unwrap();
        pages.push(shared.clone());
        if let Some(c) = self.ready_conn() {
            let mut st = shared.state.lock().unwrap();
            for m in model::page_objects(self, &shared, &st) {
                c.send(m.into_bytes());
            }
            st.announced = true;
        }
        drop(pages);
        self.pages_cv.notify_all();
        Ok(id)
    }

    /// Drops a closed page.
    pub fn remove_page(&self, id: u64) {
        self.pages.lock().unwrap().retain(|p| p.id != id);
        self.pages_cv.notify_all();
    }
}

fn default_engine() -> &'static str {
    if cfg!(any(target_os = "windows", target_os = "android")) { "chromium" } else { "webkit" }
}

/// One page (one webview). State shared by the UI thread and the command threads.
pub struct Shared {
    pub id: u64,
    pub core: Arc<Core>,
    pub ui: Ui,
    pub state: Mutex<PageState>,
    pub cv: Condvar,
    pub input: Mutex<InputState>,
    pub page_guid: String,
    pub frame_guid: String,
}

impl Shared {
    /// Guid of frame `n` of this page (0 is the main frame).
    pub fn frame_guid_of(&self, n: u64) -> String {
        if n == 0 { self.frame_guid.clone() } else { format!("frame@{}.{n}", self.id) }
    }

    fn detach_frames(&self, gone: Vec<u64>, out: &mut Vec<String>) {
        for n in gone {
            let guid = self.frame_guid_of(n);
            out.push(model::event(&self.page_guid, "frameDetached", &format!(r#"{{"frame":{{"guid":"{guid}"}}}}"#)));
            out.push(model::dispose(&guid));
        }
    }

    /// Called by backends on the UI thread.
    pub fn on_backend_event(&self, ev: BackendEvent) {
        let frame = self.frame_guid.as_str();
        let mut out: Vec<String> = Vec::new();
        let mut closed = false;
        {
            let mut st = self.state.lock().unwrap();
            match ev {
                BackendEvent::Committed { url } => {
                    let gone: Vec<u64> = st.frames.drain(..).rev().map(|f| f.n).collect();
                    self.detach_frames(gone, &mut out);
                    st.url = url.clone();
                    st.nav_seq += 1;
                    st.last_nav_error = None;
                    if st.load {
                        out.push(model::event(frame, "loadstate", r#"{"remove":"load"}"#));
                    }
                    if st.dcl {
                        out.push(model::event(frame, "loadstate", r#"{"remove":"domcontentloaded"}"#));
                    }
                    st.dcl = false;
                    st.load = false;
                    out.push(model::event(frame, "navigated", &format!(r#"{{"url":{},"name":"","newDocument":{{}}}}"#, model::js(&url))));
                }
                BackendEvent::DomContentLoaded => {
                    if !st.dcl {
                        st.dcl = true;
                        out.push(model::event(frame, "loadstate", r#"{"add":"domcontentloaded"}"#));
                    }
                }
                BackendEvent::Load => {
                    if !st.dcl {
                        st.dcl = true;
                        out.push(model::event(frame, "loadstate", r#"{"add":"domcontentloaded"}"#));
                    }
                    if !st.load {
                        st.load = true;
                        out.push(model::event(frame, "loadstate", r#"{"add":"load"}"#));
                    }
                }
                BackendEvent::NavigationFailed { url, error } => {
                    st.last_nav_error = Some(error.clone());
                    st.nav_seq += 1;
                    out.push(model::event(
                        frame,
                        "navigated",
                        &format!(r#"{{"url":{},"name":"","error":{}}}"#, model::js(&url), model::js(&error)),
                    ));
                }
                BackendEvent::Page(json) => {
                    if let Some(m) = context::page_event(self, &json) {
                        out.extend(m);
                    }
                }
                BackendEvent::Dialog { kind, message, default_value } => {
                    let id = self.core.next_id.fetch_add(1, Ordering::Relaxed);
                    st.dialogs.push_back(id);
                    out.extend(model::dialog_messages(self, id, kind, &message, &default_value));
                }
                BackendEvent::Closed => {
                    if !st.closed {
                        st.closed = true;
                        closed = true;
                        out.push(model::event(&self.page_guid, "close", "{}"));
                    }
                }
                BackendEvent::Crashed => {
                    st.crashed = true;
                    out.push(model::event(&self.page_guid, "crash", "{}"));
                }
                BackendEvent::Frame { key, parent, url, name, state } => {
                    let existing = st.frames.iter().position(|f| f.key == key);
                    let i = match existing {
                        Some(i) => {
                            if state == "attached" {
                                // A new document in this frame: its children are gone.
                                let gone = st.remove_frames_below(&key, false);
                                self.detach_frames(gone, &mut out);
                                let i = st.frames.iter().position(|f| f.key == key).unwrap_or(0);
                                let f = &mut st.frames[i];
                                let guid = self.frame_guid_of(f.n);
                                if f.load {
                                    out.push(model::event(&guid, "loadstate", r#"{"remove":"load"}"#));
                                }
                                if f.dcl {
                                    out.push(model::event(&guid, "loadstate", r#"{"remove":"domcontentloaded"}"#));
                                }
                                f.dcl = false;
                                f.load = false;
                                f.nav_seq += 1;
                                f.main_ready = 0;
                                f.url = url.clone();
                                f.name = name.clone();
                                out.push(model::event(
                                    &guid,
                                    "navigated",
                                    &format!(r#"{{"url":{},"name":{},"newDocument":{{}}}}"#, model::js(&url), model::js(&name)),
                                ));
                            }
                            Some(i)
                        }
                        None => {
                            let parent_n = if parent == "m" { Some(0) } else { st.frames.iter().find(|f| f.key == parent).map(|f| f.n) };
                            match parent_n {
                                Some(parent_n) => {
                                    st.frame_seq += 1;
                                    let n = st.frame_seq;
                                    let f =
                                        ChildFrame { n, key: key.clone(), parent: parent_n, url, name, nav_seq: 1, ..Default::default() };
                                    out.extend(model::child_frame_objects(self, &f));
                                    st.frames.push(f);
                                    Some(st.frames.len() - 1)
                                }
                                // The parent is unknown (already detached): ignore the orphan.
                                None => None,
                            }
                        }
                    };
                    if let Some(i) = i {
                        let f = &mut st.frames[i];
                        let guid = self.frame_guid_of(f.n);
                        if (state == "dcl" || state == "load") && !f.dcl {
                            f.dcl = true;
                            out.push(model::event(&guid, "loadstate", r#"{"add":"domcontentloaded"}"#));
                        }
                        if state == "load" && !f.load {
                            f.load = true;
                            out.push(model::event(&guid, "loadstate", r#"{"add":"load"}"#));
                        }
                    }
                }
                BackendEvent::FrameDetached { key } => {
                    let gone = st.remove_frames_below(&key, true);
                    self.detach_frames(gone, &mut out);
                }
            }
            if !out.is_empty()
                && st.announced
                && let Some(c) = self.core.ready_conn()
            {
                for m in out {
                    c.send(m.into_bytes());
                }
            }
        }
        self.cv.notify_all();
        if closed {
            self.core.remove_page(self.id);
            ui::remove_backend(self.id);
        }
    }

    /// Sends a message to the client when this page is announced to it.
    pub fn send(&self, m: String) {
        if self.state.lock().unwrap().announced
            && let Some(c) = self.core.ready_conn()
        {
            c.send(m.into_bytes());
        }
    }
}

/// Starts the loopback WebSocket server for `core` and prints the endpoint line.
#[cfg(feature = "automation")]
pub fn listen(core: &Arc<Core>) -> Result<String, Error> {
    use crate::{ENV_ENDPOINT_FILE, ENV_PORT};
    use std::net::{Ipv4Addr, TcpListener};
    if core.listening.swap(true, Ordering::SeqCst) {
        return Err(Error::AlreadyAttached);
    }
    let port: u16 = std::env::var(ENV_PORT).ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
        core.listening.store(false, Ordering::SeqCst);
        Error::Bind(e)
    })?;
    let addr = listener.local_addr().map_err(Error::Bind)?;
    let token = new_token();
    *core.token.lock().unwrap() = token.clone();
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
    let core = core.clone();
    std::thread::Builder::new().name("playwright-webview".into()).spawn(move || conn::serve(listener, core)).map_err(Error::Bind)?;
    Ok(endpoint)
}

#[cfg(feature = "automation")]
fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("playwright-webview: no OS randomness");
    let mut s = String::with_capacity(32);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

#[cfg(all(test, feature = "automation"))]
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
