//! Playwright for native apps.
//!
//! `playwright-webview` is an automation agent for an app's system webviews. It speaks Playwright's own
//! wire protocol, so Playwright's clients drive the webviews like pages of a browser:
//!
//! - **Embedded** ([`Agent`], feature `embedded`): the app runs Playwright's client itself (for example
//!   `playwright-webview/client` in its own UI webview) and carries protocol messages over its own channel
//!   with [`Agent::connect`]. Nothing listens on a socket, so this is fit for shipped builds. Each webview
//!   added with [`Agent::add_page`] is a page of one browser context; [`Agent::on_new_page`] lets
//!   `context.newPage()` create more.
//! - **Test server** ([`attach`], feature `automation`): serves the protocol on `127.0.0.1` with a token so
//!   external clients (`webkit.connect`, the test fixture) can drive a debug build.
//!
//! ```no_run
//! # #[cfg(feature = "wry")]
//! # fn demo(webview: &wry::WebView) -> Result<(), playwright_webview::Error> {
//! let handle = playwright_webview::attach(webview)?;
//! // With PLAYWRIGHT_WEBVIEW=1 set, the endpoint is printed as
//! // PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN
//! # let _ = handle; Ok(()) }
//! ```
//!
//! # Security
//!
//! The test server is a remote-control backdoor by design. It is compiled only with the `automation`
//! feature, refuses release builds unless `allow-release-builds` is also set, binds only to
//! `127.0.0.1`, requires a random token in the URL, and starts only when `PLAYWRIGHT_WEBVIEW=1`.
//! The embedded agent opens nothing: only code the app gives the [`Connection`] to can drive its pages.
//! Without either feature, [`attach`] is an empty function and adds no code.
#![warn(missing_docs)]

#[cfg(all(feature = "automation", not(debug_assertions), not(feature = "allow-release-builds")))]
compile_error!(
    "playwright-webview: the `automation` feature opens a remote-control server and is refused in release builds. \
     Enable it only in debug or test builds, or also enable `allow-release-builds` if you really need it."
);

mod error;
pub use error::Error;

// The bridge is used by each backend; on targets without one yet it is linked but unused.
#[cfg(all(
    feature = "embedded",
    not(any(
        all(target_os = "linux", feature = "webkitgtk"),
        all(target_os = "windows", feature = "webview2"),
        all(target_os = "macos", feature = "wkwebview"),
        all(target_os = "android", feature = "android")
    ))
))]
use playwright_webview_bridge as _;

#[cfg(feature = "embedded")]
mod agent;
#[cfg(feature = "embedded")]
mod backends;

/// Internal message encoding, exposed for the criterion benches in `benches/`. Not a public API.
#[cfg(feature = "bench")]
#[doc(hidden)]
pub mod bench {
    use crate::agent::{conn::Incoming, model};

    /// Parses one protocol command the way the connection thread does; returns the params length.
    pub fn decode(raw: &[u8]) -> usize {
        let msg: Incoming = serde_json::from_slice(raw).expect("valid command");
        msg.params().len() + msg.id_json().len()
    }
    /// Encodes a command result.
    pub fn result(id: &str, result: &str) -> Vec<u8> {
        model::result_message(id, result)
    }
    /// Encodes an event message.
    pub fn event(guid: &str, method: &str, params: &str) -> String {
        model::event(guid, method, params)
    }
    /// Looks up whether the pinned protocol has a command.
    pub fn has_command(iface: &str, method: &str) -> bool {
        playwright_webview_protocol::has_command(iface, method)
    }
}

/// Environment variable that must be `1` for the server to start.
pub const ENV_ENABLE: &str = "PLAYWRIGHT_WEBVIEW";
/// Optional file the endpoint line is also written to.
pub const ENV_ENDPOINT_FILE: &str = "PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE";
/// Optional fixed port (default: a random free port).
pub const ENV_PORT: &str = "PLAYWRIGHT_WEBVIEW_PORT";

/// Returned by [`attach`]. Keeps the agent alive; dropping it does not stop the server, so the app
/// can ignore it.
#[derive(Debug, Default)]
pub struct Handle {
    endpoint: Option<String>,
}

impl Handle {
    /// The `ws://127.0.0.1:PORT/TOKEN` endpoint, or `None` when the server is not running
    /// (feature off, or `PLAYWRIGHT_WEBVIEW` not set to `1`).
    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }
}

/// Webviews that [`attach`] and [`Agent::add_page`] accept. Implemented for `wry::WebView` (feature
/// `wry`), `webkit2gtk::WebView` (feature `webkitgtk`, Linux) and [`RawWebKitWebView`].
#[cfg(feature = "embedded")]
pub trait Attachable {
    #[doc(hidden)]
    fn __attach(&self, core: &std::sync::Arc<agent::Core>) -> Result<u64, Error>;
}

/// A `WebKitWebView*` from any binding of WebKitGTK 4.1 (for example an app whose `webkit2gtk` crate
/// version differs from this crate's). The pointer must be a live `WebKitWebView` owned by the GTK main
/// thread; [`Agent::add_page`] takes its own reference.
#[cfg(all(feature = "embedded", target_os = "linux", feature = "webkitgtk"))]
#[derive(Debug, Clone, Copy)]
pub struct RawWebKitWebView(pub *mut std::ffi::c_void);

/// Identifies a page of an [`Agent`].
pub type PageId = u64;

/// An embedded agent: one browser context whose pages are the app's webviews.
///
/// Create it once, add each webview with [`add_page`](Agent::add_page) on the UI thread, then
/// [`connect`](Agent::connect) Playwright's client to it. Clones share the same agent.
#[cfg(feature = "embedded")]
#[derive(Clone)]
pub struct Agent {
    core: std::sync::Arc<agent::Core>,
}

#[cfg(feature = "embedded")]
impl Default for Agent {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "embedded")]
impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent").field("pages", &self.core.pages.lock().unwrap().len()).finish()
    }
}

#[cfg(feature = "embedded")]
impl Agent {
    /// A new agent with no pages and no connection.
    pub fn new() -> Agent {
        Agent { core: agent::Core::new() }
    }

    /// Adds a webview as a page. Call it on the UI thread after the webview exists. A connected client
    /// sees the page at once (`context.on('page')`). The page closes when the webview is destroyed.
    pub fn add_page<W: Attachable + ?Sized>(&self, webview: &W) -> Result<PageId, Error> {
        let t0 = std::time::Instant::now();
        let r = webview.__attach(&self.core);
        if std::env::var("PLAYWRIGHT_WEBVIEW_DEBUG").as_deref() == Ok("1") {
            eprintln!("[pwwv] add_page ready in {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
        }
        r
    }

    /// Ids of the open pages, oldest first.
    pub fn pages(&self) -> Vec<PageId> {
        self.core.pages.lock().unwrap().iter().map(|p| p.id).collect()
    }

    /// Sets what `context.newPage()` does: `create` makes a webview, attaches it with
    /// [`add_page`](Agent::add_page) (on the UI thread), and returns its id. It is called on a worker
    /// thread, never the UI thread, and may block until the webview is attached.
    pub fn on_new_page(&self, create: impl Fn() -> Result<PageId, String> + Send + Sync + 'static) {
        *self.core.new_page.lock().unwrap() = Some(std::sync::Arc::new(create));
    }

    /// Connects a client in-process. `on_message` receives each protocol message (a JSON string) for the
    /// client, on any thread; pass each message from the client to [`Connection::send`]. One client at a
    /// time: this fails with [`Error::Busy`] until the current [`Connection`] is dropped.
    pub fn connect(&self, on_message: impl Fn(String) + Send + Sync + 'static) -> Result<Connection, Error> {
        let sink: agent::conn::Sink = std::sync::Arc::new(move |bytes: Vec<u8>| {
            on_message(String::from_utf8(bytes).unwrap_or_default());
        });
        let handle = agent::conn::connect_embedded(&self.core, sink)?;
        Ok(Connection { core: self.core.clone(), handle })
    }

    /// Android: makes this the agent that the Java helper adds WebViews to. In Java (or Kotlin), on the main
    /// thread, `dev.pwwv.Pwwv.attach(webView, listener)` makes a WebView a page of this agent and reports its
    /// [`PageId`] to the listener; `Pwwv.detach(webView)` before destroying it closes the page. Unless
    /// [`on_new_page`](Agent::on_new_page) set a handler, `context.newPage()` asks the factory set with
    /// `Pwwv.setPageFactory`. Pages are driven through the WebView's DevTools socket, which this turns on
    /// for the whole app (`WebView.setWebContentsDebuggingEnabled`): only the app itself and adb can reach it.
    #[cfg(all(target_os = "android", feature = "android"))]
    pub fn attach_android(&self) {
        backends::android::register(&self.core);
    }

    /// Also serves the protocol on `127.0.0.1` for external clients and returns the `ws://` endpoint
    /// (printed as `PLAYWRIGHT_WEBVIEW_ENDPOINT=...`). For tests and debug builds.
    #[cfg(feature = "automation")]
    pub fn listen(&self) -> Result<String, Error> {
        agent::listen(&self.core)
    }
}

/// An in-process client connection made by [`Agent::connect`]. Dropping it disconnects.
#[cfg(feature = "embedded")]
pub struct Connection {
    core: std::sync::Arc<agent::Core>,
    handle: agent::conn::ConnHandle,
}

#[cfg(feature = "embedded")]
impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection").field("id", &self.handle.id).finish()
    }
}

#[cfg(feature = "embedded")]
impl Connection {
    /// Passes one protocol message (a JSON string) from the client to the agent. Returns at once;
    /// replies and events arrive through the `on_message` callback. Do not call it on the UI thread while
    /// holding a lock the UI thread needs.
    pub fn send(&self, message: &str) {
        agent::conn::dispatch(&self.core, &self.handle, message.as_bytes().to_vec());
    }
}

#[cfg(feature = "embedded")]
impl Drop for Connection {
    fn drop(&mut self) {
        agent::conn::disconnect(&self.core, &self.handle);
    }
}

#[cfg(feature = "automation")]
static GLOBAL: std::sync::OnceLock<Agent> = std::sync::OnceLock::new();

/// Attaches the test server to a webview. Call it on the UI thread after the webview exists.
///
/// The server starts only when `PLAYWRIGHT_WEBVIEW=1` is set. It prints one line to stdout,
/// `PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN`, and also writes it to the file named by
/// `PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE` when that is set. One webview per process; use [`Agent`] for more.
#[cfg(feature = "automation")]
pub fn attach<W: Attachable + ?Sized>(webview: &W) -> Result<Handle, Error> {
    if std::env::var(ENV_ENABLE).as_deref() != Ok("1") {
        return Ok(Handle::default());
    }
    if GLOBAL.get().is_some() {
        return Err(Error::AlreadyAttached);
    }
    let agent = GLOBAL.get_or_init(Agent::new);
    let t0 = std::time::Instant::now();
    agent.add_page(webview)?;
    let endpoint = agent.listen()?;
    if std::env::var("PLAYWRIGHT_WEBVIEW_DEBUG").as_deref() == Ok("1") {
        eprintln!("[pwwv] attach ready in {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(Handle { endpoint: Some(endpoint) })
}

/// Attaches the test server to a webview. Without the `automation` feature this does nothing
/// and compiles to no code.
#[cfg(not(feature = "automation"))]
#[inline(always)]
pub fn attach<W: ?Sized>(_webview: &W) -> Result<Handle, Error> {
    Ok(Handle { endpoint: None })
}
