//! The fixed object model served to clients and helpers that build protocol messages.
//!
//! One agent exposes one browser with one context. Each attached webview is a page, `page@N` with main
//! frame `frame@N`; handles carry their page: `element-handle@N:id`, `handle@N:id`.

use super::handlers::ProtoError;
use super::{Core, PageState, Shared};
use std::sync::atomic::{AtomicU64, Ordering};

pub const PLAYWRIGHT: &str = "Playwright";
pub const BROWSER: &str = "browser@1";
pub const CONTEXT: &str = "browser-context@1";
pub const TRACING: &str = "tracing@1";
pub const REQUEST_TRACING: &str = "tracing@2";
pub const REQUEST: &str = "request-context@1";
pub const DEBUGGER: &str = "debugger@1";

/// Interface name for a guid, or None for unknown guids.
pub fn type_of(guid: &str) -> Option<&'static str> {
    Some(match guid {
        PLAYWRIGHT => "Playwright",
        BROWSER => "Browser",
        CONTEXT => "BrowserContext",
        TRACING | REQUEST_TRACING => "Tracing",
        REQUEST => "APIRequestContext",
        DEBUGGER => "Debugger",
        g if g.starts_with("page@") => "Page",
        g if g.starts_with("frame@") => "Frame",
        g if g.starts_with("binding-call@") => "BindingCall",
        g if g.starts_with("route@") => "Route",
        g if g.starts_with("request@") => "Request",
        g if g.starts_with("browser-type@") => "BrowserType",
        g if g.starts_with("android@") => "Android",
        g if g.starts_with("electron@") => "Electron",
        g if g.starts_with("element-handle@") => "ElementHandle",
        g if g.starts_with("handle@") => "JSHandle",
        g if g.starts_with("dialog@") => "Dialog",
        g if g.starts_with("console@") => "ConsoleMessage",
        g if g.starts_with("disposable@") => "Disposable",
        g if g.starts_with("writable-stream@") => "WritableStream",
        _ => return None,
    })
}

/// JSON-encodes a string.
pub fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

pub fn event(guid: &str, method: &str, params: &str) -> String {
    format!(r#"{{"guid":{},"method":{},"params":{}}}"#, js(guid), js(method), params)
}

pub fn create(parent: &str, ty: &str, guid: &str, initializer: &str) -> String {
    format!(
        r#"{{"guid":{},"method":"__create__","params":{{"type":{},"initializer":{},"guid":{}}}}}"#,
        js(parent),
        js(ty),
        initializer,
        js(guid)
    )
}

pub fn dispose(guid: &str) -> String {
    format!(r#"{{"guid":{},"method":"__dispose__","params":{{}}}}"#, js(guid))
}

/// A reply. An empty `result` sends no result field, which void methods such as
/// WritableStream.write need: the client treats any returned object there as an error.
pub fn result_message(id: &str, result: &str) -> Vec<u8> {
    let mut s = String::with_capacity(result.len() + 24);
    s.push_str(r#"{"id":"#);
    s.push_str(id);
    if !result.is_empty() {
        s.push_str(r#","result":"#);
        s.push_str(result);
    }
    s.push('}');
    s.into_bytes()
}

pub fn error_message(id: &str, e: &ProtoError) -> Vec<u8> {
    let mut s = format!(
        r#"{{"id":{id},"error":{{"error":{{"message":{},"name":{},"stack":{}}}}}"#,
        js(&e.message),
        js(e.name),
        js(&format!("{}: {}", e.name, e.message))
    );
    if let Some(d) = &e.details {
        s.push_str(r#","errorDetails":"#);
        s.push_str(d);
    }
    if !e.log.is_empty() {
        s.push_str(r#","log":"#);
        s.push_str(&serde_json::to_string(&e.log).unwrap_or_else(|_| "[]".into()));
    }
    s.push('}');
    s.into_bytes()
}

/// Page id a guid belongs to: `page@N`, `frame@N` (or `frame@N.k`), `element-handle@N:x`, `handle@N:x`,
/// `dialog@N:x`, `binding-call@N:x`, `route@N:x`, `request@N:x`.
pub fn page_of(guid: &str) -> Option<u64> {
    let rest = guid.split_once('@')?.1;
    let end = rest.find([':', '.']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The frame number in a guid: `frame@3.2` and `element-handle@3.2:17` -> 2; 0 for the main frame.
pub fn frame_of(guid: &str) -> u64 {
    let rest = guid.split_once('@').map(|(_, r)| r).unwrap_or("");
    let head = rest.split(':').next().unwrap_or("");
    head.split_once('.').and_then(|(_, n)| n.parse().ok()).unwrap_or(0)
}

/// Creation of a child frame and its `frameAttached` event.
pub fn child_frame_objects(p: &Shared, f: &super::ChildFrame) -> Vec<String> {
    let guid = p.frame_guid_of(f.n);
    let mut states = Vec::new();
    if f.dcl {
        states.push("\"domcontentloaded\"");
    }
    if f.load {
        states.push("\"load\"");
    }
    vec![
        create(
            &p.page_guid,
            "Frame",
            &guid,
            &format!(
                r#"{{"url":{},"name":{},"parentFrame":{{"guid":"{}"}},"loadStates":[{}]}}"#,
                js(&f.url),
                js(&f.name),
                p.frame_guid_of(f.parent),
                states.join(",")
            ),
        ),
        event(&p.page_guid, "frameAttached", &format!(r#"{{"frame":{{"guid":"{guid}"}}}}"#)),
    ]
}

/// The per-page part of a handle guid (`element-handle@3:17` -> `17`).
pub fn local_id(guid: &str) -> &str {
    let rest = guid.rsplit('@').next().unwrap_or("0");
    rest.rsplit(':').next().unwrap_or(rest)
}

/// Objects created in response to `initialize`, in dependency order.
pub fn initial_objects(core: &Core, pages: &[std::sync::Arc<Shared>]) -> Vec<String> {
    let (engine, version) = core.engine.lock().unwrap().clone();
    let (w, h) = pages.first().map(|p| p.state.lock().unwrap().viewport).unwrap_or((800, 600));
    let mut v = Vec::with_capacity(16 + pages.len() * 3);
    for name in ["chromium", "firefox", "webkit"] {
        v.push(create("", "BrowserType", &format!("browser-type@{name}"), &format!(r#"{{"executablePath":"","name":"{name}"}}"#)));
    }
    v.push(create("", "Android", "android@1", "{}"));
    v.push(create("", "Electron", "electron@1", "{}"));
    // Like Playwright's server, the pre-launched browser is a child of its BrowserType.
    v.push(create(
        &format!("browser-type@{engine}"),
        "Browser",
        BROWSER,
        &format!(r#"{{"version":{},"name":"{engine}","browserName":"{engine}"}}"#, js(&version)),
    ));
    v.push(create(BROWSER, "Tracing", TRACING, "{}"));
    v.push(create(BROWSER, "Tracing", REQUEST_TRACING, "{}"));
    v.push(create(BROWSER, "APIRequestContext", REQUEST, &format!(r#"{{"tracing":{{"guid":"{REQUEST_TRACING}"}}}}"#)));
    v.push(create(BROWSER, "Debugger", DEBUGGER, "{}"));
    v.push(create(
        BROWSER,
        "BrowserContext",
        CONTEXT,
        &format!(
            r#"{{"debugger":{{"guid":"{DEBUGGER}"}},"requestContext":{{"guid":"{REQUEST}"}},"tracing":{{"guid":"{TRACING}"}},"options":{{"viewport":{{"width":{w},"height":{h}}},"selectorEngines":[]}}}}"#
        ),
    ));
    v.push(event(BROWSER, "context", &format!(r#"{{"context":{{"guid":"{CONTEXT}"}}}}"#)));
    for p in pages.iter() {
        let mut st = p.state.lock().unwrap();
        v.extend(page_objects(core, p, &st));
        st.announced = true;
    }
    v.push(create("", "Playwright", PLAYWRIGHT, &format!(
        r#"{{"chromium":{{"guid":"browser-type@chromium"}},"firefox":{{"guid":"browser-type@firefox"}},"webkit":{{"guid":"browser-type@webkit"}},"android":{{"guid":"android@1"}},"electron":{{"guid":"electron@1"}},"preLaunchedBrowser":{{"guid":"{BROWSER}"}}}}"#
    )));
    v
}

/// The Frame and Page objects of one page and the context's `page` event.
pub fn page_objects(_core: &Core, p: &Shared, st: &PageState) -> Vec<String> {
    let mut states = Vec::new();
    if st.dcl {
        states.push("\"domcontentloaded\"");
    }
    if st.load {
        states.push("\"load\"");
    }
    let (w, h) = st.viewport;
    vec![
        create(CONTEXT, "Frame", &p.frame_guid, &format!(r#"{{"url":{},"name":"","loadStates":[{}]}}"#, js(&st.url), states.join(","))),
        create(
            CONTEXT,
            "Page",
            &p.page_guid,
            &format!(
                r#"{{"mainFrame":{{"guid":"{}"}},"viewportSize":{{"width":{w},"height":{h}}},"isClosed":{}}}"#,
                p.frame_guid, st.closed
            ),
        ),
        event(CONTEXT, "page", &format!(r#"{{"page":{{"guid":"{}"}}}}"#, p.page_guid)),
    ]
    .into_iter()
    .chain(st.frames.iter().flat_map(|f| child_frame_objects(p, f)))
    .collect()
}

/// Messages announcing a JavaScript dialog.
pub fn dialog_messages(p: &Shared, id: u64, kind: &str, message: &str, default_value: &str) -> Vec<String> {
    let guid = format!("dialog@{}:{id}", p.id);
    vec![
        create(
            CONTEXT,
            "Dialog",
            &guid,
            &format!(
                r#"{{"page":{{"guid":"{}"}},"type":{},"message":{},"defaultValue":{}}}"#,
                p.page_guid,
                js(kind),
                js(message),
                js(default_value)
            ),
        ),
        event(CONTEXT, "dialog", &format!(r#"{{"dialog":{{"guid":"{guid}"}}}}"#)),
    ]
}

/// Converts an event posted by the page into protocol messages.
///
/// Console messages: `{"e":"console","type":"log","text":"..","url":"..","line":1,"column":1}`.
/// Page errors: `{"e":"pageerror","message":"..","name":"..","stack":".."}`.
#[cfg(test)]
pub fn page_event_to_protocol(page: &str, json: &str, ids: &AtomicU64) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    page_value_to_protocol(page, &v, ids)
}

pub fn page_value_to_protocol(page: &str, v: &serde_json::Value, ids: &AtomicU64) -> Option<Vec<String>> {
    let pid = page_of(page).unwrap_or(0);
    match v.get("e")?.as_str()? {
        "console" => {
            let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("log");
            let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("");
            let url = v.get("url").and_then(|t| t.as_str()).unwrap_or("");
            let line = v.get("line").and_then(|t| t.as_i64()).unwrap_or(0);
            let col = v.get("column").and_then(|t| t.as_i64()).unwrap_or(0);
            let args = v.get("args").and_then(|a| a.as_array()).cloned().unwrap_or_default();
            let mut out = Vec::new();
            let mut handles = Vec::new();
            for a in args {
                let id = ids.fetch_add(1, Ordering::Relaxed);
                let guid = format!("handle@{pid}:c{id}");
                let preview = a.as_str().unwrap_or("").to_string();
                out.push(create(CONTEXT, "JSHandle", &guid, &format!(r#"{{"preview":{}}}"#, js(&preview))));
                handles.push(format!(r#"{{"guid":"{guid}"}}"#));
            }
            out.push(event(
                CONTEXT,
                "console",
                &format!(
                    r#"{{"type":{},"text":{},"args":[{}],"location":{{"url":{},"lineNumber":{line},"columnNumber":{col}}},"page":{{"guid":"{page}"}},"timestamp":{}}}"#,
                    js(ty),
                    js(text),
                    handles.join(","),
                    js(url),
                    now_ms()
                ),
            ));
            Some(out)
        }
        "pageerror" => {
            let message = v.get("message").and_then(|t| t.as_str()).unwrap_or("");
            let name = v.get("name").and_then(|t| t.as_str()).unwrap_or("Error");
            let stack = v.get("stack").and_then(|t| t.as_str()).unwrap_or("");
            let url = v.get("url").and_then(|t| t.as_str()).unwrap_or("");
            let line = v.get("line").and_then(|t| t.as_i64()).unwrap_or(0);
            let col = v.get("column").and_then(|t| t.as_i64()).unwrap_or(0);
            // JavaScriptCore stacks do not repeat the message; the client prints the stack.
            let head = format!("{name}: {message}");
            let stack = if stack.starts_with(&head) { stack.to_string() } else { format!("{head}\n{stack}") };
            Some(vec![event(
                CONTEXT,
                "pageError",
                &format!(
                    r#"{{"error":{{"error":{{"message":{},"name":{},"stack":{}}}}},"page":{{"guid":"{page}"}},"location":{{"url":{},"line":{line},"column":{col}}}}}"#,
                    js(message),
                    js(name),
                    js(&stack),
                    js(url)
                ),
            )])
        }
        _ => None,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_valid_json() {
        let m = create("", "Browser", BROWSER, r#"{"a":1}"#);
        let v: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(v["params"]["guid"], BROWSER);
        let r = String::from_utf8(result_message("7", "")).unwrap();
        assert_eq!(r, r#"{"id":7}"#);
        assert_eq!(String::from_utf8(result_message("7", "{}")).unwrap(), r#"{"id":7,"result":{}}"#);
        let e =
            ProtoError { name: "TimeoutError", message: "Timeout 5ms exceeded.".into(), details: Some("{}".into()), log: vec!["x".into()] };
        let v: serde_json::Value = serde_json::from_slice(&error_message("3", &e)).unwrap();
        assert_eq!(v["error"]["error"]["name"], "TimeoutError");
        assert_eq!(v["log"][0], "x");
    }

    #[test]
    fn console_events_convert() {
        let ids = AtomicU64::new(1);
        let out = page_event_to_protocol("page@1", r#"{"e":"console","type":"log","text":"hi","args":["hi"]}"#, &ids).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out[1].contains(r#""text":"hi""#));
        assert!(page_event_to_protocol("page@1", r#"{"e":"nope"}"#, &ids).is_none());
    }

    #[test]
    fn types() {
        assert_eq!(type_of("frame@2"), Some("Frame"));
        assert_eq!(page_of("element-handle@3:17"), Some(3));
        assert_eq!(page_of("frame@4.2"), Some(4));
        assert_eq!(local_id("element-handle@3:17"), "17");
        assert_eq!(page_of("browser-context@1"), Some(1));
        assert_eq!(type_of("browser-type@webkit"), Some("BrowserType"));
        assert_eq!(type_of("nope"), None);
    }
}
