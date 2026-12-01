//! Android WebView backend. Android's WebView is Chromium: with
//! `WebView.setWebContentsDebuggingEnabled(true)` it serves the Chrome DevTools Protocol on the abstract
//! socket `@webview_devtools_remote_<pid>`, inside the app's own process. Scripts, navigation, input and
//! screenshots go through that socket. Dialogs and closing go through the Java helper `dev.pwwv.Pwwv`
//! (`android/java/dev/pwwv/Pwwv.java`), which calls [`Java_dev_pwwv_Pwwv_nativeAttach`] once the WebView
//! is laid out.
//!
//! The agent's UI thread here is a Rust thread (`pwwv-ui`) that owns the DevTools connection; the
//! Android main thread is only touched through the Java helper.

use crate::ENV_PORT;
use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, Reply};
use crate::agent::{self, INJECTED, PageState, Shared};
use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::jint;
use playwright_webview_bridge::{Bridge, BridgeError, BridgeOptions, World};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char};
use std::io::{self, Read, Write};
use std::os::android::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::Message;
use tungstenite::protocol::{Role, WebSocket};

/// Binding the main-world hooks post through (console, page errors).
const PAGE_BINDING: &str = "__pwwvPage";

/// Work for the `pwwv-ui` thread.
enum Msg {
    Task(ui::Task),
    /// One message from the DevTools socket.
    Cdp(String),
    /// The DevTools socket closed.
    Eof,
    Dialog {
        kind: &'static str,
        message: String,
        default_value: String,
    },
}

static TX: OnceLock<Sender<Msg>> = OnceLock::new();
static JAVA: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

fn send(msg: Msg) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(msg);
    }
}

/// `Pwwv.nativeAttach(port, width, height)`: starts the agent. `port` 0 picks a free port; the size is
/// the WebView's in CSS pixels. Returns at once; the endpoint is written to logcat (tag `pwwv`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeAttach(env: JNIEnv, class: JClass, port: jint, width: jint, height: jint) {
    if TX.get().is_some() {
        return log("already attached");
    }
    match (env.get_java_vm(), env.new_global_ref(&class)) {
        (Ok(vm), Ok(class)) => {
            let _ = JAVA.set((vm, class));
        }
        _ => return log("cannot reach the JVM"),
    }
    let (tx, rx) = mpsc::channel();
    let _ = TX.set(tx);
    let size = (width.max(1), height.max(1));
    let spawned = std::thread::Builder::new().name("pwwv-ui".into()).spawn(move || {
        if let Err(e) = run(rx, port, size) {
            log(&format!("not attached: {e}"));
        }
    });
    if let Err(e) = spawned {
        log(&format!("not attached: {e}"));
    }
}

/// `Pwwv.nativeDialog(kind, message, defaultValue)`: a JavaScript dialog is waiting for
/// [`Backend::answer_dialog`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeDialog(
    mut env: JNIEnv,
    _: JClass,
    kind: JString,
    message: JString,
    default_value: JString,
) {
    let mut text = |s: &JString| env.get_string(s).map(String::from).unwrap_or_default();
    let kind = match text(&kind).as_str() {
        "alert" => "alert",
        "confirm" => "confirm",
        "prompt" => "prompt",
        _ => "beforeunload",
    };
    send(Msg::Dialog { kind, message: text(&message), default_value: text(&default_value) });
}

fn run(rx: Receiver<Msg>, port: i32, size: (i32, i32)) -> Result<(), String> {
    // The page target appears once the WebView has a document; give it a moment.
    let deadline = Instant::now() + Duration::from_secs(20);
    let (ws_url, url) = loop {
        match page_target() {
            Ok(Some(t)) => break t,
            r if Instant::now() > deadline => return Err(format!("no DevTools page target ({r:?})")),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let version = http_get("/json/version")
        .ok()
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v["Browser"].as_str().map(|s| s.rsplit('/').next().unwrap_or(s).to_string()))
        .unwrap_or_default();

    let stream = devtools_socket().map_err(|e| format!("DevTools socket: {e}"))?;
    let write_half = stream.try_clone().map_err(|e| e.to_string())?;
    let (mut reader, _) = tungstenite::client::client(ws_url.as_str(), stream).map_err(|e| format!("DevTools handshake: {e}"))?;
    // Reads and writes run on different threads, each on its own handle of the socket.
    let mut writer = WebSocket::from_raw_socket(write_half, Role::Client, None);
    let tx = TX.get().ok_or("no channel")?.clone();
    std::thread::Builder::new()
        .name("pwwv-devtools".into())
        .spawn(move || {
            loop {
                match reader.read() {
                    Ok(Message::Text(t)) => {
                        if tx.send(Msg::Cdp(t.to_string())).is_err() {
                            return;
                        }
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = tx.send(Msg::Eof);
        })
        .map_err(|e| e.to_string())?;

    let bridge = Bridge::install(
        move |text| writer.send(Message::Text(text.into())).map_err(io::Error::other),
        BridgeOptions { name: "pwwv", payload: INJECTED },
    )
    .map_err(|e| e.to_string())?;
    for (method, params) in [
        ("Page.enable", json!({})),
        ("Inspector.enable", json!({})),
        ("Runtime.addBinding", json!({ "name": PAGE_BINDING })),
        // Keyboard and focus events reach the page whether or not the app has focus.
        ("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })),
        (
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": format!("if(self===top){}", super::PAGE_HOOKS.replace("__POST__", &format!("globalThis.{PAGE_BINDING}&&{{postMessage:globalThis.{PAGE_BINDING}}}"))) }),
        ),
    ] {
        bridge.cdp(method, &params.to_string(), |_| {});
    }

    if port > 0 {
        // SAFETY: set before the agent's threads start; nothing else in the app reads it.
        unsafe { std::env::set_var(ENV_PORT, port.to_string()) };
    }
    let ui = ui::Ui::new(|t| send(Msg::Task(t)));
    let initial = PageState { url, dcl: true, load: true, viewport: size, ..Default::default() };
    let slot: Rc<RefCell<Option<Rc<Android>>>> = Rc::default();
    let installed = slot.clone();
    let handle = agent::start(ui, "chromium", version, initial, move |shared: Arc<Shared>| {
        let b = Rc::new(Android {
            bridge,
            shared,
            loading: Cell::new(false),
            buttons: Cell::new(0),
            viewport: Cell::new(size),
            history: RefCell::new((Vec::new(), 0)),
            init_scripts: Rc::default(),
            pending: RefCell::new(Vec::new()),
        });
        if let Err(e) = subscribe(&b) {
            log(&format!("cannot subscribe to DevTools events: {e}"));
        }
        b.refresh_history();
        ui::set_backend(b.clone());
        *installed.borrow_mut() = Some(b);
    })
    .map_err(|e| e.to_string())?;
    log(&format!("PLAYWRIGHT_WEBVIEW_ENDPOINT={}", handle.endpoint().unwrap_or_default()));

    let b = slot.borrow_mut().take().ok_or("backend not installed")?;
    for msg in rx {
        match msg {
            Msg::Task(t) => t(),
            Msg::Cdp(text) => b.bridge.transport().dispatch(&text),
            Msg::Dialog { kind, message, default_value } => {
                b.shared.on_backend_event(BackendEvent::Dialog { kind, message, default_value })
            }
            Msg::Eof => {
                b.bridge.transport().fail_all("DevTools socket closed");
                b.shared.on_backend_event(BackendEvent::Closed);
            }
        }
    }
    Ok(())
}

struct Android {
    bridge: Bridge,
    shared: Arc<Shared>,
    loading: Cell<bool>,
    /// Mouse buttons held, as the DevTools Protocol's `buttons` bit mask.
    buttons: Cell<u32>,
    viewport: Cell<(i32, i32)>,
    /// Session history entry ids and the current index, refreshed after each navigation.
    history: RefCell<(Vec<i64>, usize)>,
    /// Our init script ids to DevTools', which arrive asynchronously (None until then).
    init_scripts: Rc<RefCell<HashMap<u64, Option<String>>>>,
    /// Replies of in-flight page calls, failed at once when a new document commits.
    pending: RefCell<Vec<Slot>>,
}

type Slot = Rc<RefCell<Option<Reply<String>>>>;

impl Android {
    fn track(&self, reply: Reply<String>) -> Slot {
        let slot = Rc::new(RefCell::new(Some(reply)));
        let mut pending = self.pending.borrow_mut();
        pending.retain(|s| s.borrow().is_some());
        pending.push(slot.clone());
        slot
    }

    fn fail_pending(&self) {
        let slots: Vec<Slot> = self.pending.borrow_mut().drain(..).collect();
        for s in slots {
            if let Some(reply) = s.borrow_mut().take() {
                reply(Err(bridge_err(BridgeError::Navigated)));
            }
        }
    }

    fn refresh_history(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.bridge.cdp("Page.getNavigationHistory", "{}", move |r| {
            let (Some(b), Ok(v)) = (weak.upgrade(), r) else { return };
            let ids = v["entries"].as_array().map(|e| e.iter().filter_map(|e| e["id"].as_i64()).collect()).unwrap_or_default();
            *b.history.borrow_mut() = (ids, v["currentIndex"].as_u64().unwrap_or(0) as usize);
        });
    }
}

fn subscribe(b: &Rc<Android>) -> Result<(), BridgeError> {
    let on = |event: &str, f: fn(&Rc<Android>, &Value)| {
        let weak: Weak<Android> = Rc::downgrade(b);
        b.bridge.subscribe(event, move |params| {
            if let (Some(b), Ok(v)) = (weak.upgrade(), serde_json::from_str::<Value>(params)) {
                f(&b, &v);
            }
        })
    };
    on("Page.frameStartedLoading", |b, _| b.loading.set(true))?;
    on("Page.frameNavigated", |b, v| {
        let frame = &v["frame"];
        if frame.get("parentId").is_some() {
            return;
        }
        b.fail_pending();
        b.bridge.new_document();
        // Error pages carry the URL that failed; the failure itself is reported by navigate().
        if frame.get("unreachableUrl").is_none() {
            let url = format!("{}{}", frame["url"].as_str().unwrap_or(""), frame["urlFragment"].as_str().unwrap_or(""));
            b.shared.on_backend_event(BackendEvent::Committed { url });
        }
        b.refresh_history();
    })?;
    on("Page.navigatedWithinDocument", |b, _| b.refresh_history())?;
    on("Page.domContentEventFired", |b, _| b.shared.on_backend_event(BackendEvent::DomContentLoaded))?;
    on("Page.loadEventFired", |b, _| {
        b.loading.set(false);
        b.shared.on_backend_event(BackendEvent::Load);
    })?;
    on("Page.frameStoppedLoading", |b, _| b.loading.set(false))?;
    on("Inspector.targetCrashed", |b, _| b.shared.on_backend_event(BackendEvent::Crashed))?;
    on("Inspector.detached", |b, _| b.shared.on_backend_event(BackendEvent::Closed))?;
    on("Runtime.bindingCalled", |b, v| {
        if v["name"] != PAGE_BINDING {
            return;
        }
        // DOMContentLoaded comes from Page.domContentEventFired.
        if let Some(text) = v["payload"].as_str()
            && !text.contains(r#""e":"dcl""#)
        {
            b.shared.on_backend_event(BackendEvent::Page(text.to_string()));
        }
    })?;
    Ok(())
}

impl Backend for Android {
    fn call(&self, method: &str, args_json: &str, reply: Reply<String>) {
        let slot = self.track(reply);
        self.bridge.call(method, args_json, move |r| {
            if let Some(reply) = slot.borrow_mut().take() {
                reply(r.map_err(bridge_err));
            }
        });
    }

    fn eval_main(&self, body: String, reply: Reply<String>) {
        let slot = self.track(reply);
        self.bridge.run_async(World::Main, body, move |r| {
            if let Some(reply) = slot.borrow_mut().take() {
                reply(r.map_err(bridge_err));
            }
        });
    }

    fn eval_main_args(&self, body: String, args_json: String, reply: Reply<String>) {
        let slot = self.track(reply);
        self.bridge.run_async_with_args(World::Main, &body, &[("__pwwvArgs", &args_json)], move |r| {
            if let Some(reply) = slot.borrow_mut().take() {
                reply(r.map_err(bridge_err));
            }
        });
    }

    fn navigate(&self, url: &str) {
        self.loading.set(true);
        let (shared, url) = (self.shared.clone(), url.to_string());
        self.bridge.cdp("Page.navigate", &json!({ "url": url }).to_string(), move |r| {
            let error = match r {
                Ok(v) => v["errorText"].as_str().filter(|e| !e.is_empty()).map(str::to_string),
                Err(e) => Some(bridge_err(e)),
            };
            if let Some(error) = error {
                shared.on_backend_event(BackendEvent::NavigationFailed { url, error });
            }
        });
    }

    fn reload(&self) {
        self.bridge.cdp("Page.reload", "{}", |_| {});
    }

    fn history(&self, delta: i32) -> bool {
        let (ids, current) = &*self.history.borrow();
        let i = *current as i64 + delta as i64;
        if delta == 0 || i < 0 || i as usize >= ids.len() {
            return false;
        }
        self.bridge.cdp("Page.navigateToHistoryEntry", &json!({ "entryId": ids[i as usize] }).to_string(), |_| {});
        true
    }

    fn screenshot(&self, full_page: bool, clip: Option<[f64; 4]>, reply: Reply<Vec<u8>>) {
        super::cdp::screenshot(&self.bridge, full_page, clip, reply, bridge_err);
    }

    fn input(&self, ev: InputEvent) {
        let (method, params) = super::cdp::command(ev, &self.buttons);
        self.bridge.cdp(method, &params.to_string(), |_| {});
    }

    fn viewport(&self) -> (i32, i32) {
        self.viewport.get()
    }

    fn is_loading(&self) -> bool {
        self.loading.get()
    }

    fn set_viewport(&self, width: i32, height: i32) {
        self.viewport.set((width, height));
        let params = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
        self.bridge.cdp("Emulation.setDeviceMetricsOverride", &params.to_string(), |_| {});
    }

    fn add_init_script(&self, id: u64, source: &str) {
        self.init_scripts.borrow_mut().insert(id, None);
        let (map, bridge) = (self.init_scripts.clone(), self.bridge.clone());
        self.bridge.cdp("Page.addScriptToEvaluateOnNewDocument", &json!({ "source": source }).to_string(), move |r| {
            let Some(script_id) = r.ok().and_then(|v| v["identifier"].as_str().map(str::to_string)) else { return };
            let mut m = map.borrow_mut();
            match m.get_mut(&id) {
                Some(slot) => *slot = Some(script_id),
                // Removed before DevTools answered.
                None => bridge.cdp("Page.removeScriptToEvaluateOnNewDocument", &json!({ "identifier": script_id }).to_string(), |_| {}),
            }
        });
    }

    fn remove_init_script(&self, id: u64) {
        if let Some(Some(script_id)) = self.init_scripts.borrow_mut().remove(&id) {
            self.bridge.cdp("Page.removeScriptToEvaluateOnNewDocument", &json!({ "identifier": script_id }).to_string(), |_| {});
        }
    }

    fn answer_dialog(&self, accept: bool, prompt_text: Option<String>) {
        java(|env, class| {
            let text = match &prompt_text {
                Some(t) => JObject::from(env.new_string(t)?),
                None => JObject::null(),
            };
            env.call_static_method(class, "answer", "(ZLjava/lang/String;)V", &[JValue::Bool(accept as u8), JValue::Object(&text)])?;
            Ok(())
        });
    }

    fn close(&self) {
        if !java(|env, class| env.call_static_method(class, "close", "()V", &[]).map(drop)) {
            self.shared.on_backend_event(BackendEvent::Closed);
        }
    }
}

/// Calls into the Java helper from the `pwwv-ui` thread. Returns whether the call succeeded.
fn java(f: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<()>) -> bool {
    let Some((vm, class)) = JAVA.get() else { return false };
    let Ok(mut env) = vm.attach_current_thread_permanently() else { return false };
    let ok = f(&mut env, <&JClass>::from(class.as_obj())).is_ok();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        return false;
    }
    ok
}

fn devtools_socket() -> io::Result<UnixStream> {
    let addr = SocketAddr::from_abstract_name(format!("webview_devtools_remote_{}", std::process::id()))?;
    let s = UnixStream::connect_addr(&addr)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    Ok(s)
}

/// The WebSocket URL and current URL of the WebView's page target, once there is one.
fn page_target() -> io::Result<Option<(String, String)>> {
    let list: Value = serde_json::from_str(&http_get("/json/list")?).map_err(io::Error::other)?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["type"] == "page")
        .and_then(|t| Some((t["webSocketDebuggerUrl"].as_str()?.to_string(), t["url"].as_str().unwrap_or("about:blank").to_string()))))
}

/// A GET on the DevTools socket's HTTP side; returns the body.
fn http_get(path: &str) -> io::Result<String> {
    let mut s = devtools_socket()?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
            if len.is_some_and(|len| buf.len() >= end + 4 + len) {
                return Ok(String::from_utf8_lossy(&buf[end + 4..end + 4 + len.unwrap_or(0)]).into_owned());
            }
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            let end = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| io::Error::other("bad DevTools reply"))?;
            return Ok(String::from_utf8_lossy(&buf[end + 4..]).into_owned());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn bridge_err(e: BridgeError) -> String {
    match e {
        BridgeError::Navigated => "Execution context was destroyed, most likely because of a navigation".into(),
        BridgeError::Script(m) | BridgeError::Webview(m) => m,
    }
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: i32, tag: *const c_char, text: *const c_char) -> i32;
}

/// Writes one line to logcat with tag `pwwv`.
fn log(msg: &str) {
    let text = CString::new(msg.replace('\0', "")).unwrap_or_default();
    // SAFETY: both pointers are valid NUL-terminated strings for the duration of the call.
    unsafe { __android_log_write(4, c"pwwv".as_ptr(), text.as_ptr()) };
}
