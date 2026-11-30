//! Routes protocol commands to their implementations.

use super::conn::{ConnHandle, Incoming};
use super::{Shared, model, page};
use std::sync::Arc;

/// An error returned to the client in Playwright's error shape.
#[derive(Debug, Clone)]
pub struct ProtoError {
    pub name: &'static str,
    pub message: String,
    /// JSON for `errorDetails`.
    pub details: Option<String>,
    pub log: Vec<String>,
}

impl ProtoError {
    pub fn new(message: impl Into<String>) -> ProtoError {
        ProtoError { name: "Error", message: message.into(), details: None, log: Vec::new() }
    }

    pub fn timeout(ms: f64) -> ProtoError {
        ProtoError { name: "TimeoutError", message: format!("Timeout {}ms exceeded.", ms as u64), details: None, log: Vec::new() }
    }

    pub fn closed() -> ProtoError {
        ProtoError {
            name: "TargetClosedError",
            message: "Target page, context or browser has been closed".into(),
            details: None,
            log: Vec::new(),
        }
    }

    pub fn unsupported(ty: &str, method: &str) -> ProtoError {
        ProtoError::new(format!(
            "{ty}.{method} is not supported on {} by playwright-webview {}. See docs/platform-support.md.",
            platform(),
            env!("CARGO_PKG_VERSION")
        ))
    }

    pub fn with_log(mut self, log: Vec<String>) -> ProtoError {
        self.log = log;
        self
    }
}

pub fn platform() -> &'static str {
    if cfg!(target_os = "linux") {
        "Linux (WebKitGTK)"
    } else if cfg!(target_os = "windows") {
        "Windows (WebView2)"
    } else if cfg!(target_os = "macos") {
        "macOS (WKWebView)"
    } else if cfg!(target_os = "android") {
        "Android (System WebView)"
    } else if cfg!(target_os = "ios") {
        "iOS (WKWebView)"
    } else {
        "this platform"
    }
}

pub type Reply = Result<String, ProtoError>;

/// Commands that never touch the UI thread and finish immediately run on the reader thread.
pub fn is_inline(msg: &Incoming) -> bool {
    matches!(
        model::type_of(&msg.guid),
        Some(
            "Tracing"
                | "Debugger"
                | "BrowserType"
                | "Android"
                | "Electron"
                | "APIRequestContext"
                | "Browser"
                | "Playwright"
                | "WritableStream"
        )
    )
}

pub fn handle(shared: &Arc<Shared>, conn: &ConnHandle, msg: &Incoming) -> Reply {
    let Some(ty) = model::type_of(&msg.guid) else {
        return Err(ProtoError::new(format!("Unknown object {}", msg.guid)));
    };
    let m = msg.method.as_str();
    match ty {
        "Frame" => page::frame(shared, conn, msg, m),
        "Page" => page::page(shared, conn, msg, m),
        "JSHandle" | "ElementHandle" => page::js_handle(shared, conn, msg, m),
        "BrowserContext" => match m {
            "addInitScript" => page::add_init_script(shared, conn, msg),
            "createTempFiles" => page::create_temp_files(shared, conn, msg),
            "close" => Ok("{}".into()),
            "setDefaultTimeoutNoReply" | "setDefaultNavigationTimeoutNoReply" => Ok("{}".into()),
            "updateSubscription" | "setWebSocketInterceptionPatterns" => Ok("{}".into()),
            "pause" | "enableRecorder" | "disableRecorder" => Ok("{}".into()),
            _ => Err(ProtoError::unsupported(ty, m)),
        },
        "Browser" => match m {
            "close" | "killForTests" => Ok("{}".into()),
            "newContext" | "newContextForReuse" => Err(ProtoError::new(format!(
                "Browser.newContext is not supported by playwright-webview: an app exposes one context with one page. \
                 Use browser.contexts()[0].pages()[0] instead. ({})",
                platform()
            ))),
            "newBrowserCDPSession" | "startTracing" | "stopTracing" => Err(ProtoError::unsupported(ty, m)),
            _ => Err(ProtoError::unsupported(ty, m)),
        },
        "Tracing" => match m {
            "tracingStart" | "tracingStartChunk" | "tracingGroup" | "tracingGroupEnd" | "tracingStop" => Ok("{}".into()),
            "tracingStopChunk" => Ok(r#"{"entries":[]}"#.into()),
            _ => Err(ProtoError::unsupported(ty, m)),
        },
        "Debugger" | "APIRequestContext" => match m {
            "dispose" => Ok("{}".into()),
            _ => Err(ProtoError::unsupported(ty, m)),
        },
        "Dialog" => page::dialog(shared, msg, m),
        "Disposable" => match m {
            "dispose" => page::dispose_init_script(shared, conn, msg),
            _ => Err(ProtoError::unsupported(ty, m)),
        },
        "WritableStream" => page::writable_stream(shared, msg, m),
        _ => Err(ProtoError::unsupported(ty, m)),
    }
}
