//! Cross-platform JS-to-host bridge for system webviews.
//!
//! The bridge installs a tiny page-side shim (`__pwwvBridge`) plus an optional payload script, lazily,
//! the first time it is needed in each document. Host-to-page calls go through
//! [`Bridge::call`]; page-to-host events are batched per animation frame and delivered to the
//! handler set with [`Bridge::on_event`].
//!
//! Everything runs on the UI thread. Callbacks are invoked on the UI thread.
#![warn(missing_docs)]

mod framing;
pub use framing::{decode_events, encode_call};

#[cfg(all(feature = "webkitgtk", target_os = "linux"))]
mod webkitgtk;
#[cfg(all(feature = "webkitgtk", target_os = "linux"))]
pub use webkitgtk::{Bridge, connect_messages};

#[cfg(all(feature = "wkwebview", target_os = "macos"))]
mod wkwebview;
#[cfg(all(feature = "wkwebview", target_os = "macos"))]
pub use wkwebview::Bridge;

#[cfg(any(all(feature = "webview2", target_os = "windows"), all(feature = "android", target_os = "android")))]
pub mod cdp;

#[cfg(all(feature = "webview2", target_os = "windows"))]
mod webview2;
#[cfg(all(feature = "webview2", target_os = "windows"))]
pub use webview2::Bridge;

#[cfg(all(feature = "android", target_os = "android"))]
mod android;
#[cfg(all(feature = "android", target_os = "android"))]
pub use android::Bridge;

/// Errors returned by bridge calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    /// The page threw. The string is the JavaScript error message.
    Script(String),
    /// The document went away during the call (navigation, reload, close).
    Navigated,
    /// The webview rejected the call for another reason.
    Webview(String),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeError::Script(m) => write!(f, "{m}"),
            BridgeError::Navigated => write!(f, "execution context was destroyed, most likely because of a navigation"),
            BridgeError::Webview(m) => write!(f, "webview error: {m}"),
        }
    }
}

impl std::error::Error for BridgeError {}

/// Which JavaScript world a call runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum World {
    /// The page's own world. Page scripts can see and change globals here.
    Main,
    /// The bridge's isolated world. Shares the DOM, not the globals.
    Isolated,
}

/// Options for [`Bridge::install`].
#[derive(Debug, Clone)]
pub struct BridgeOptions {
    /// Name of the native message handler, also used for the isolated world.
    pub name: &'static str,
    /// Script evaluated after the shim in each new document, on first use. It registers handlers
    /// with `__pwwvBridge.handle(method, fn)`.
    pub payload: &'static str,
}

impl Default for BridgeOptions {
    fn default() -> Self {
        BridgeOptions { name: "pwwv", payload: "" }
    }
}

/// The page-side shim source with the handler name filled in.
pub fn shim_source(name: &str) -> String {
    include_str!("shim.js").replace("__NAME__", &format!("{name:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shim_names_handler() {
        let s = shim_source("pwwv");
        assert!(s.contains("messageHandlers[\"pwwv\"]"));
        assert!(!s.contains("__NAME__"));
    }

    #[test]
    fn error_messages_are_readable() {
        assert!(BridgeError::Navigated.to_string().contains("navigation"));
        assert_eq!(BridgeError::Script("boom".into()).to_string(), "boom");
    }
}
