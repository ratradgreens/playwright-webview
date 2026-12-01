//! Playwright for native apps.
//!
//! `playwright-webview` is an automation agent that an app bundles in its debug or test builds. It
//! serves Playwright's own wire protocol on `127.0.0.1`, so any standard Playwright client (JS, Python,
//! Java, .NET, Rust) can drive the app's system webview with `browserType.connect(endpoint)`.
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
//! The server is a remote-control backdoor by design. It is compiled only with the `automation`
//! feature, refuses release builds unless `allow-release-builds` is also set, binds only to
//! `127.0.0.1`, requires a random token in the URL, and starts only when `PLAYWRIGHT_WEBVIEW=1`.
//! Without the `automation` feature, [`attach`] is an empty function and adds no code.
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
    feature = "automation",
    not(any(
        all(target_os = "linux", feature = "webkitgtk"),
        all(target_os = "windows", feature = "webview2"),
        all(target_os = "macos", feature = "wkwebview")
    ))
))]
use playwright_webview_bridge as _;

#[cfg(feature = "automation")]
mod agent;
#[cfg(feature = "automation")]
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

/// Webviews that [`attach`] accepts. Implemented for `wry::WebView` (feature `wry`) and
/// `webkit2gtk::WebView` (feature `webkitgtk`, Linux).
#[cfg(feature = "automation")]
pub trait Attachable {
    #[doc(hidden)]
    fn __attach(&self) -> Result<Handle, Error>;
}

/// Attaches the automation agent to a webview. Call it on the UI thread after the webview exists.
///
/// The server starts only when `PLAYWRIGHT_WEBVIEW=1` is set. It prints one line to stdout,
/// `PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN`, and also writes it to the file named by
/// `PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE` when that is set.
#[cfg(feature = "automation")]
pub fn attach<W: Attachable + ?Sized>(webview: &W) -> Result<Handle, Error> {
    if std::env::var(ENV_ENABLE).as_deref() != Ok("1") {
        return Ok(Handle::default());
    }
    let t0 = std::time::Instant::now();
    let r = webview.__attach();
    if std::env::var("PLAYWRIGHT_WEBVIEW_DEBUG").as_deref() == Ok("1") {
        eprintln!("[pwwv] attach ready in {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    r
}

/// Attaches the automation agent to a webview. Without the `automation` feature this does nothing
/// and compiles to no code.
#[cfg(not(feature = "automation"))]
#[inline(always)]
pub fn attach<W: ?Sized>(_webview: &W) -> Result<Handle, Error> {
    Ok(Handle { endpoint: None })
}
