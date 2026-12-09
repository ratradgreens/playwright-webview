//! Android WebView backend. Android's WebView is Chromium: with `WebView.setWebContentsDebuggingEnabled(true)`
//! it serves the Chrome DevTools Protocol on the abstract socket `@webview_devtools_remote_<pid>`, inside
//! the app's own process (Chromium accepts connections only from the app's own user and adb). Each WebView
//! is one DevTools page target; scripts, navigation, input, screenshots, cookies and child frames go
//! through one connection per WebView. Dialogs, closing and new WebViews go through the Java helper
//! `dev.pwwv.Pwwv` (`android/java/dev/pwwv/Pwwv.java`).
//!
//! Java tags the WebView's document with a random string (`globalThis.__pwwvTag`) and calls
//! [`Java_dev_pwwv_Pwwv_nativeAttach`]; a helper thread then finds the page target whose document carries
//! the tag. Every page's backend lives on one Rust thread (`pwwv-ui`), the agent's UI thread here; the
//! Android main thread is only touched through the Java helper.

use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, NetCookie, Reply};
use crate::agent::{Core, INJECTED, PageState, Shared};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use playwright_webview_bridge::{Bridge, BridgeError, BridgeOptions, World};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, c_char};
use std::io::{self, Read, Write};
use std::os::android::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::Message;
use tungstenite::protocol::{Role, WebSocket};

use super::frames::{self, Frames, ROUTE};

/// Binding the main-world hooks post through (console, page errors).
const PAGE_BINDING: &str = "__pwwvPage";
/// Binding the frame agent posts through, in the bridge's world of every frame.
const FRAME_BINDING: &str = "__pwwvFrameUp";
/// Ids of the commands sent while finding a WebView's target: above any id the bridge uses, and within
/// the 32-bit integer DevTools accepts as an id.
const PROBE_ID: u64 = 2_000_000_000;

type Ws = WebSocket<UnixStream>;

/// Work for the `pwwv-ui` thread.
enum Msg {
    Task(ui::Task),
    /// A WebView's DevTools connection is open: make it a page.
    Open(Box<Open>),
    /// One message from connection `conn`.
    Cdp(u64, String),
    /// Connection `conn` closed.
    Eof(u64),
    Dialog {
        tag: String,
        kind: &'static str,
        message: String,
        default_value: String,
    },
    /// The app destroyed the WebView tagged `tag`.
    Detach(String),
}

struct Open {
    tag: String,
    conn: u64,
    target: String,
    ws: Ws,
    url: String,
    ready_state: String,
    size: (i32, i32),
    version: String,
    core: Arc<Core>,
    serve: bool,
}

static UI: OnceLock<Sender<Msg>> = OnceLock::new();
static JAVA: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();
/// The agent `Pwwv.attach` adds WebViews to (set by `Agent::attach_android`).
static AGENT: Mutex<Option<Arc<Core>>> = Mutex::new(None);
/// Page targets that belong to an attached WebView, by DevTools target id.
static CLAIMED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// `newPage` requests waiting for the Java page factory, by request id.
static NEW_PAGES: Mutex<Option<HashMap<u64, NewPageReply>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(1);

type NewPageReply = SyncSender<Result<u64, String>>;

fn send(msg: Msg) {
    let tx = UI.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("pwwv-ui".into()).spawn(move || ui_thread(rx)).expect("playwright-webview: cannot start pwwv-ui");
        tx
    });
    let _ = tx.send(msg);
}

/// Makes `core` the agent that `Pwwv.attach` adds WebViews to. `context.newPage()` asks the Java page
/// factory (`Pwwv.setPageFactory`) unless the app set its own handler.
pub(crate) fn register(core: &Arc<Core>) {
    *AGENT.lock().unwrap() = Some(core.clone());
    set_new_page(core, -1);
}

fn set_new_page(core: &Arc<Core>, port: i32) {
    let mut slot = core.new_page.lock().unwrap();
    if slot.is_none() {
        *slot = Some(Arc::new(move || new_page(port)));
    }
}

/// `context.newPage()`: asks Java for a new WebView and waits until it is a page.
fn new_page(port: i32) -> Result<u64, String> {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(1);
    NEW_PAGES.lock().unwrap().get_or_insert_default().insert(id, tx);
    let mut asked = false;
    let called = java(|env, class| {
        asked = env.call_static_method(class, "newPage", "(JI)Z", &[JValue::Long(id as jlong), JValue::Int(port)])?.z()?;
        Ok(())
    });
    if !called || !asked {
        NEW_PAGES.lock().unwrap().get_or_insert_default().remove(&id);
        return Err("no WebView factory: call Pwwv.setPageFactory in the app".into());
    }
    let r =
        rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| Err("the page factory did not attach a WebView within 30 s".into()));
    NEW_PAGES.lock().unwrap().get_or_insert_default().remove(&id);
    r
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    if s.is_null() {
        return String::new();
    }
    env.get_string(s).map(String::from).unwrap_or_default()
}

fn remember_java(env: &JNIEnv, class: &JClass) {
    if JAVA.get().is_none()
        && let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class))
    {
        let _ = JAVA.set((vm, class));
    }
}

/// `Pwwv.nativeInit()` (from `setPageFactory`): remembers the class, so `context.newPage()` can ask the
/// page factory before any WebView was attached.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeInit(env: JNIEnv, class: JClass) {
    remember_java(&env, &class);
}

/// `Pwwv.nativeAttach(tag, width, height, port)`: the WebView's document carries `tag`; make it a page.
/// `port` < 0 adds it to the app's agent (`Agent::attach_android`); otherwise to the test server's agent,
/// which listens on `port` (0 picks one; feature `automation`). The size is the WebView's in CSS pixels.
/// Returns at once; `Pwwv.attached(tag, pageId, error)` reports the outcome.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeAttach(
    mut env: JNIEnv,
    class: JClass,
    tag: JString,
    width: jint,
    height: jint,
    port: jint,
) {
    remember_java(&env, &class);
    let tag = text(&mut env, &tag);
    let core = if port < 0 { AGENT.lock().unwrap().clone() } else { test_core(port) };
    let Some(core) = core else {
        return attached(
            &tag,
            Err(if port < 0 {
                "no agent: call Agent::attach_android() in Rust first".into()
            } else {
                "the test server needs playwright-webview's feature `automation`".into()
            }),
        );
    };
    let size = (width.max(1), height.max(1));
    let spawned = std::thread::Builder::new().name("pwwv-find".into()).spawn(move || match find(&tag) {
        Ok((ws, target, url, ready_state)) => {
            let version = browser_version();
            let conn = SEQ.fetch_add(1, Ordering::Relaxed);
            send(Msg::Open(Box::new(Open { tag, conn, target, ws, url, ready_state, size, version, core, serve: port >= 0 })));
        }
        Err(e) => attached(&tag, Err(e)),
    });
    if let Err(e) = spawned {
        log(&format!("cannot start pwwv-find: {e}"));
    }
}

#[cfg(feature = "automation")]
fn test_core(port: i32) -> Option<Arc<Core>> {
    static TEST: OnceLock<crate::Agent> = OnceLock::new();
    let agent = TEST.get_or_init(|| {
        if port > 0 {
            // SAFETY: set before the server reads it, on first use; nothing else in the app reads it.
            unsafe { std::env::set_var(crate::ENV_PORT, port.to_string()) };
        }
        crate::Agent::new()
    });
    set_new_page(&agent.core, port);
    Some(agent.core.clone())
}

#[cfg(not(feature = "automation"))]
fn test_core(_port: i32) -> Option<Arc<Core>> {
    None
}

/// `Pwwv.nativeDetach(tag)`: the app destroyed the WebView.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeDetach(mut env: JNIEnv, _: JClass, tag: JString) {
    send(Msg::Detach(text(&mut env, &tag)));
}

/// `Pwwv.nativeDialog(tag, kind, message, defaultValue)`: a JavaScript dialog waits for
/// [`Backend::answer_dialog`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeDialog(
    mut env: JNIEnv,
    _: JClass,
    tag: JString,
    kind: JString,
    message: JString,
    default_value: JString,
) {
    let kind = match text(&mut env, &kind).as_str() {
        "alert" => "alert",
        "confirm" => "confirm",
        "prompt" => "prompt",
        _ => "beforeunload",
    };
    let (tag, message, default_value) = (text(&mut env, &tag), text(&mut env, &message), text(&mut env, &default_value));
    send(Msg::Dialog { tag, kind, message, default_value });
}

/// `Pwwv.nativeNewPage(request, pageId, error)`: the page factory's WebView for a `newPage` request is a
/// page (`error` null), or could not be made.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pwwv_Pwwv_nativeNewPage(mut env: JNIEnv, _: JClass, request: jlong, page: jlong, error: JString) {
    let r = if error.is_null() { Ok(page as u64) } else { Err(text(&mut env, &error)) };
    if let Some(tx) = NEW_PAGES.lock().unwrap().get_or_insert_default().remove(&(request as u64)) {
        let _ = tx.send(r);
    }
}

/// Tells Java how attaching `tag` went.
fn attached(tag: &str, r: Result<u64, String>) {
    if let Err(e) = &r {
        log(&format!("not attached: {e}"));
    }
    java(|env, class| {
        let tag = JObject::from(env.new_string(tag)?);
        let (id, err) = match &r {
            Ok(id) => (*id as jlong, JObject::null()),
            Err(e) => (-1, JObject::from(env.new_string(e)?)),
        };
        env.call_static_method(
            class,
            "attached",
            "(Ljava/lang/String;JLjava/lang/String;)V",
            &[JValue::Object(&tag), JValue::Long(id), JValue::Object(&err)],
        )?;
        Ok(())
    });
}

/// Finds the page target whose document carries `tag`. Returns its open connection, target id, URL and
/// `document.readyState`. Asks Java to tag the document again while it is not found (a navigation may
/// have replaced the tagged document).
fn find(tag: &str) -> Result<(Ws, String, String, String), String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut retagged = Instant::now();
    let mut last = String::from("no page targets");
    loop {
        match page_targets() {
            Ok(targets) => {
                for t in targets {
                    if CLAIMED.lock().unwrap().get_or_insert_default().contains(&t.id) {
                        continue;
                    }
                    match probe(&t.ws_url, tag) {
                        Ok(Some((ws, url, ready_state))) => {
                            CLAIMED.lock().unwrap().get_or_insert_default().insert(t.id.clone());
                            return Ok((ws, t.id, url, ready_state));
                        }
                        Ok(None) => {}
                        Err(e) => last = format!("{}: {e}", t.ws_url),
                    }
                }
            }
            Err(e) => last = e.to_string(),
        }
        if Instant::now() > deadline {
            return Err(format!("no DevTools page target carries this WebView's tag ({last})"));
        }
        if retagged.elapsed() > Duration::from_millis(500) {
            retagged = Instant::now();
            java(|env, class| {
                let t = JObject::from(env.new_string(tag)?);
                env.call_static_method(class, "retag", "(Ljava/lang/String;)V", &[JValue::Object(&t)]).map(drop)
            });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Connects to a page target and reads its document's tag. Returns the connection, URL and ready state
/// when the tag is `tag`; closes the connection otherwise.
fn probe(ws_url: &str, tag: &str) -> Result<Option<(Ws, String, String)>, String> {
    let stream = devtools_socket().map_err(|e| e.to_string())?;
    let (mut ws, _) = tungstenite::client::client(ws_url, stream).map_err(|e| e.to_string())?;
    let expr = "JSON.stringify([String(globalThis.__pwwvTag||''),location.href,document.readyState])";
    let cmd = json!({ "id": PROBE_ID, "method": "Runtime.evaluate", "params": { "expression": expr, "returnByValue": true } });
    ws.send(Message::Text(cmd.to_string().into())).map_err(|e| e.to_string())?;
    loop {
        let Message::Text(t) = ws.read().map_err(|e| e.to_string())? else { continue };
        let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
        if v["id"].as_u64() != Some(PROBE_ID) {
            continue;
        }
        let parts: Vec<String> = v["result"]["result"]["value"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        if parts.len() == 3 && parts[0] == tag {
            // The tag has done its job; page scripts need not see it.
            let clean =
                json!({ "id": PROBE_ID + 1, "method": "Runtime.evaluate", "params": { "expression": "delete globalThis.__pwwvTag" } });
            ws.send(Message::Text(clean.to_string().into())).map_err(|e| e.to_string())?;
            ws.get_ref().set_read_timeout(None).map_err(|e| e.to_string())?;
            return Ok(Some((ws, parts[1].clone(), parts[2].clone())));
        }
        let _ = ws.close(None);
        return Ok(None);
    }
}

fn ui_thread(rx: Receiver<Msg>) {
    let mut pages: HashMap<u64, Rc<Android>> = HashMap::new();
    let mut by_tag: HashMap<String, u64> = HashMap::new();
    for msg in rx {
        match msg {
            Msg::Task(t) => t(),
            Msg::Open(o) => {
                let (tag, conn) = (o.tag.clone(), o.conn);
                match open(*o) {
                    Ok(b) => {
                        by_tag.insert(tag, conn);
                        pages.insert(conn, b);
                    }
                    Err(e) => attached(&tag, Err(e)),
                }
            }
            Msg::Cdp(conn, text) => {
                if let Some(b) = pages.get(&conn).cloned() {
                    b.bridge.transport().dispatch(&text);
                }
            }
            Msg::Eof(conn) => {
                if let Some(b) = pages.remove(&conn) {
                    by_tag.remove(&b.tag);
                    b.gone("DevTools connection closed");
                }
            }
            Msg::Detach(tag) => {
                if let Some(b) = by_tag.remove(&tag).and_then(|c| pages.remove(&c)) {
                    b.gone("the WebView was destroyed");
                }
            }
            Msg::Dialog { tag, kind, message, default_value } => {
                if let Some(b) = by_tag.get(&tag).and_then(|c| pages.get(c)).cloned() {
                    b.shared.on_backend_event(BackendEvent::Dialog { kind, message, default_value });
                }
            }
        }
    }
}

/// Makes an open DevTools connection a page of its agent. Runs on `pwwv-ui`.
fn open(o: Open) -> Result<Rc<Android>, String> {
    let Open { tag, conn, target, ws, url, ready_state, size, version, core, serve } = o;
    let stream = ws.get_ref().try_clone().map_err(|e| e.to_string())?;
    let mut writer = WebSocket::from_raw_socket(stream.try_clone().map_err(|e| e.to_string())?, Role::Client, None);
    // Reads and writes run on different threads, each on its own handle of the socket.
    let mut reader = ws;
    std::thread::Builder::new()
        .name("pwwv-devtools".into())
        .spawn(move || {
            loop {
                match reader.read() {
                    Ok(Message::Text(t)) => send(Msg::Cdp(conn, t.to_string())),
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            send(Msg::Eof(conn));
        })
        .map_err(|e| e.to_string())?;

    let bridge = Bridge::install(
        move |text| writer.send(Message::Text(text.into())).map_err(io::Error::other),
        BridgeOptions { name: "pwwv", payload: INJECTED },
    )
    .map_err(|e| e.to_string())?;
    let hooks = format!(
        "if(self===top){}",
        super::PAGE_HOOKS.replace("__POST__", &format!("globalThis.{PAGE_BINDING}&&{{postMessage:globalThis.{PAGE_BINDING}}}"))
    );
    let (frame_agent, frame_main) = frames::scripts(&format!("{}\n{}", playwright_webview_bridge::shim_source("pwwv"), INJECTED));
    for (method, params) in [
        ("Page.enable", json!({})),
        ("Inspector.enable", json!({})),
        ("Runtime.addBinding", json!({ "name": PAGE_BINDING })),
        ("Runtime.addBinding", json!({ "name": FRAME_BINDING, "executionContextName": "pwwv" })),
        // Keyboard and focus events reach the page whether or not the app has focus.
        ("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })),
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": hooks, "runImmediately": true })),
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": frame_main, "runImmediately": true })),
        // The bridge's isolated world ("pwwv") of every frame: the same world Page.createIsolatedWorld gives it.
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": frame_agent, "worldName": "pwwv", "runImmediately": true })),
    ] {
        bridge.cdp(method, &params.to_string(), |_| {});
    }

    let ui = ui::Ui::new(|t| send(Msg::Task(t)));
    let loading = ready_state == "loading";
    // The page starts on the document that carried the tag: one committed document (nav_seq 1), so newPage
    // does not wait for a commit that already happened.
    let initial = PageState { url, dcl: !loading, load: ready_state == "complete", viewport: size, nav_seq: 1, ..Default::default() };
    let slot: RefCell<Option<Rc<Android>>> = RefCell::new(None);
    let id = core
        .add_page(ui, "chromium", version, initial, |shared: Arc<Shared>| {
            let b = Rc::new(Android {
                bridge,
                shared,
                tag: tag.clone(),
                target,
                stream,
                loading: Cell::new(loading),
                buttons: Cell::new(0),
                viewport: Cell::new(size),
                history: RefCell::new((Vec::new(), 0)),
                init_scripts: Rc::default(),
                pending: RefCell::new(Vec::new()),
                frames: Frames::default(),
            });
            if let Err(e) = subscribe(&b) {
                log(&format!("cannot subscribe to DevTools events: {e}"));
            }
            b.refresh_history();
            b.refresh_viewport();
            ui::set_backend(b.clone());
            *slot.borrow_mut() = Some(b);
        })
        .map_err(|e| e.to_string())?;
    let b = slot.into_inner().ok_or("backend not installed")?;
    catch_up_load(&b);
    if serve {
        listen(&core);
    }
    attached(&tag, Ok(id));
    Ok(b)
}

/// The document can finish loading between `probe` (which read its ready state) and `Page.enable`: its
/// `domContentEventFired` and `loadEventFired` then never come, and `waitForLoadState` would wait forever.
/// Reads the ready state again once events flow; the reply comes after any event `Page.enable` let through,
/// and the agent ignores a load state it already has.
fn catch_up_load(b: &Rc<Android>) {
    let weak = Rc::downgrade(b);
    let params = json!({ "expression": "document.readyState", "returnByValue": true });
    b.bridge.cdp("Runtime.evaluate", &params.to_string(), move |r| {
        let (Some(b), Ok(v)) = (weak.upgrade(), r) else { return };
        match v["result"]["value"].as_str() {
            Some("interactive") => b.shared.on_backend_event(BackendEvent::DomContentLoaded),
            Some("complete") => {
                b.loading.set(false);
                b.refresh_viewport();
                b.shared.on_backend_event(BackendEvent::Load);
            }
            _ => {}
        }
    });
}

#[cfg(feature = "automation")]
fn listen(core: &Arc<Core>) {
    if core.listening.load(Ordering::SeqCst) {
        return;
    }
    match crate::agent::listen(core) {
        Ok(endpoint) => log(&format!("PLAYWRIGHT_WEBVIEW_ENDPOINT={endpoint}")),
        Err(e) => log(&format!("test server not started: {e}")),
    }
}

#[cfg(not(feature = "automation"))]
fn listen(_core: &Arc<Core>) {}

struct Android {
    bridge: Bridge,
    shared: Arc<Shared>,
    tag: String,
    /// The DevTools target id, claimed while this page lives.
    target: String,
    stream: UnixStream,
    loading: Cell<bool>,
    /// Mouse buttons held, as the DevTools Protocol's `buttons` bit mask.
    buttons: Cell<u32>,
    /// The layout viewport in CSS pixels, refreshed after each load.
    viewport: Cell<(i32, i32)>,
    /// Session history entry ids and the current index, refreshed after each navigation.
    history: RefCell<(Vec<i64>, usize)>,
    /// Our init script ids to DevTools', which arrive asynchronously (None until then).
    init_scripts: Rc<RefCell<HashMap<u64, Option<String>>>>,
    /// Replies of in-flight page calls, failed at once when a new document commits.
    pending: RefCell<Vec<Slot>>,
    frames: Frames,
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
        self.frames.fail(|_| true);
    }

    /// The page is gone (connection closed or WebView destroyed): fail what waits and close it.
    fn gone(&self, why: &str) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        CLAIMED.lock().unwrap().get_or_insert_default().remove(&self.target);
        self.bridge.transport().fail_all(why);
        self.fail_pending();
        self.shared.on_backend_event(BackendEvent::Closed);
    }

    fn refresh_history(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.bridge.cdp("Page.getNavigationHistory", "{}", move |r| {
            let (Some(b), Ok(v)) = (weak.upgrade(), r) else { return };
            let ids = v["entries"].as_array().map(|e| e.iter().filter_map(|e| e["id"].as_i64()).collect()).unwrap_or_default();
            *b.history.borrow_mut() = (ids, v["currentIndex"].as_u64().unwrap_or(0) as usize);
        });
    }

    fn refresh_viewport(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.bridge.cdp("Page.getLayoutMetrics", "{}", move |r| {
            let (Some(b), Ok(m)) = (weak.upgrade(), r) else { return };
            let vp = if m["cssLayoutViewport"].is_object() { &m["cssLayoutViewport"] } else { &m["layoutViewport"] };
            let (w, h) =
                (vp["clientWidth"].as_f64().unwrap_or(0.0).round() as i32, vp["clientHeight"].as_f64().unwrap_or(0.0).round() as i32);
            if w > 0 && h > 0 {
                b.viewport.set((w, h));
                b.shared.state.lock().unwrap().viewport = (w, h);
            }
        });
    }

    fn frame_op(&self, to: &str, op: Value, reply: Reply<String>) {
        let (m, sent) = self.frames.start(to, op, reply);
        self.bridge.run_async_with_args(World::Isolated, ROUTE, &[("m", &m)], move |r| sent(r.map_err(bridge_err)));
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
    // On Chromium a page target's id is also its main frame's id.
    on("Page.frameStartedLoading", |b, v| {
        if v["frameId"] == b.target.as_str() {
            b.loading.set(true)
        }
    })?;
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
    on("Page.navigatedWithinDocument", |b, v| {
        b.refresh_history();
        if let Some(url) = v["url"].as_str() {
            b.shared.state.lock().unwrap().url = url.to_string();
        }
    })?;
    on("Page.domContentEventFired", |b, _| b.shared.on_backend_event(BackendEvent::DomContentLoaded))?;
    on("Page.loadEventFired", |b, _| {
        b.loading.set(false);
        b.refresh_viewport();
        b.shared.on_backend_event(BackendEvent::Load);
    })?;
    on("Page.frameStoppedLoading", |b, v| {
        if v["frameId"] == b.target.as_str() {
            b.loading.set(false)
        }
    })?;
    on("Inspector.targetCrashed", |b, _| b.shared.on_backend_event(BackendEvent::Crashed))?;
    on("Runtime.bindingCalled", |b, v| {
        let Some(text) = v["payload"].as_str() else { return };
        if v["name"] == FRAME_BINDING {
            b.frames.on_message(text, &b.shared);
        } else if v["name"] == PAGE_BINDING && !text.contains(r#""e":"dcl""#) {
            // DOMContentLoaded comes from Page.domContentEventFired.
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
        let tag = self.tag.clone();
        java(|env, class| {
            let tag = JObject::from(env.new_string(&tag)?);
            let text = match &prompt_text {
                Some(t) => JObject::from(env.new_string(t)?),
                None => JObject::null(),
            };
            env.call_static_method(
                class,
                "answer",
                "(Ljava/lang/String;ZLjava/lang/String;)V",
                &[JValue::Object(&tag), JValue::Bool(accept as u8), JValue::Object(&text)],
            )?;
            Ok(())
        });
    }

    fn close(&self) {
        let tag = self.tag.clone();
        let asked = java(|env, class| {
            let tag = JObject::from(env.new_string(&tag)?);
            env.call_static_method(class, "close", "(Ljava/lang/String;)V", &[JValue::Object(&tag)]).map(drop)
        });
        if !asked {
            self.shared.on_backend_event(BackendEvent::Closed);
        }
    }

    fn frame_call(&self, frame: &str, method: &str, args_json: &str, reply: Reply<String>) {
        self.frame_op(frame, json!({ "op": "call", "m": method, "a": if args_json.is_empty() { "null" } else { args_json } }), reply);
    }

    fn frame_eval(&self, frame: &str, body: String, args_json: String, reply: Reply<String>) {
        self.frame_op(frame, json!({ "op": "main", "body": body, "args": args_json }), reply);
    }

    fn frame_origin(&self, parent: &str, child: &str, reply: Reply<String>) {
        self.frame_op(parent, json!({ "op": "origin", "child": child }), reply);
    }

    fn cookies(&self, urls: Vec<String>, reply: Reply<Vec<NetCookie>>) {
        let done = move |r: Result<Value, BridgeError>| {
            reply(r.map_err(bridge_err).map(|v| v["cookies"].as_array().map(|a| a.iter().map(from_cdp).collect()).unwrap_or_default()))
        };
        if urls.is_empty() {
            // Storage.getCookies is the current name; older WebViews only have Network.getAllCookies.
            let bridge = self.bridge.clone();
            self.bridge.cdp("Storage.getCookies", "{}", move |r| match r {
                Ok(v) => done(Ok(v)),
                Err(_) => bridge.cdp("Network.getAllCookies", "{}", done),
            });
        } else {
            self.bridge.cdp("Network.getCookies", &json!({ "urls": urls }).to_string(), done);
        }
    }

    fn add_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        let list: Vec<Value> = cookies.iter().map(to_cdp).collect();
        self.bridge.cdp("Network.setCookies", &json!({ "cookies": list }).to_string(), move |r| reply(r.map(drop).map_err(bridge_err)));
    }

    fn delete_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        fn next(bridge: Bridge, mut cookies: Vec<NetCookie>, reply: Reply<()>) {
            let Some(c) = cookies.pop() else { return reply(Ok(())) };
            let params = json!({ "name": c.name, "domain": c.domain, "path": c.path });
            let b = bridge.clone();
            bridge.cdp("Network.deleteCookies", &params.to_string(), move |r| match r {
                Ok(_) => next(b, cookies, reply),
                Err(e) => reply(Err(bridge_err(e))),
            });
        }
        next(self.bridge.clone(), cookies, reply);
    }

    fn clear_cookies(&self, reply: Reply<()>) {
        self.bridge.cdp("Network.clearBrowserCookies", "{}", move |r| reply(r.map(drop).map_err(bridge_err)));
    }
}

fn from_cdp(c: &Value) -> NetCookie {
    let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
    // DevTools reports session cookies with `session: true` and expires -1 (or 0).
    let expires = c["expires"].as_f64().filter(|e| *e > 0.0 && c["session"] != true).unwrap_or(-1.0);
    NetCookie {
        name: s("name"),
        value: s("value"),
        domain: s("domain"),
        path: if c["path"].is_string() { s("path") } else { "/".into() },
        expires,
        http_only: c["httpOnly"] == true,
        secure: c["secure"] == true,
        same_site: match c["sameSite"].as_str() {
            Some("Strict") => "Strict",
            Some("None") => "None",
            _ => "Lax",
        },
    }
}

/// `Network.CookieParam` for a cookie. A host-only cookie (domain without a leading dot) is set through
/// its URL, which is how DevTools makes host-only cookies; a domain cookie through its domain.
fn to_cdp(c: &NetCookie) -> Value {
    let mut p =
        json!({ "name": c.name, "value": c.value, "path": c.path, "httpOnly": c.http_only, "secure": c.secure, "sameSite": c.same_site });
    if c.domain.starts_with('.') {
        p["domain"] = json!(c.domain);
    } else {
        p["url"] = json!(format!("{}://{}{}", if c.secure { "https" } else { "http" }, c.domain, c.path));
    }
    if c.expires > 0.0 {
        p["expires"] = json!(c.expires);
    }
    p
}

/// Calls into the Java helper from any thread. Returns whether the call succeeded.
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

struct Target {
    id: String,
    ws_url: String,
}

/// Every page target (one per WebView with a document).
fn page_targets() -> io::Result<Vec<Target>> {
    let list: Value = serde_json::from_str(&http_get("/json/list")?).map_err(io::Error::other)?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "page")
        .filter_map(|t| Some(Target { id: t["id"].as_str()?.to_string(), ws_url: t["webSocketDebuggerUrl"].as_str()?.to_string() }))
        .collect())
}

fn browser_version() -> String {
    http_get("/json/version")
        .ok()
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v["Browser"].as_str().map(|s| s.rsplit('/').next().unwrap_or(s).to_string()))
        .unwrap_or_default()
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
            if let Some(len) = len
                && buf.len() >= end + 4 + len
            {
                return Ok(String::from_utf8_lossy(&buf[end + 4..end + 4 + len]).into_owned());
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
