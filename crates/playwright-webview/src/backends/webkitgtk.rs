//! WebKitGTK backend (Linux): webkit2gtk 4.1 API through the webkit2gtk crate, input through
//! synthesized GDK events, screenshots through webkit_web_view_get_snapshot.

use crate::Error;
use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, KeyDef, MouseButton, NetCookie, Reply, modifiers};
use crate::agent::{Core, INJECTED, PageState, Shared};
use gdk_sys as gs;
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use javascriptcore::ValueExt;
use playwright_webview_bridge::Bridge;
use playwright_webview_bridge::{BridgeError, BridgeOptions, World};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::{CookieManagerExt, UserContentManagerExt, WebViewExt, WebsiteDataManagerExt};
use webkit2gtk::{
    LoadEvent, ScriptDialog, ScriptDialogType, SnapshotOptions, SnapshotRegion, UserContentInjectedFrames, UserScript,
    UserScriptInjectionTime, WebView,
};

struct WebKit {
    bridge: Bridge,
    webview: WebView,
    shared: Arc<Shared>,
    dialog: RefCell<Option<ScriptDialog>>,
    /// Synthetic event clock (ms). Advanced between separate clicks so WebKit's click counter does not
    /// merge two click() calls into a double click.
    clock: Cell<u32>,
    focused: Cell<bool>,
    init_scripts: RefCell<Vec<(u64, UserScript)>>,
    /// Replies of in-flight page calls. A new main-frame document fails them at once; WebKit itself
    /// reports such calls only seconds later.
    pending: RefCell<Vec<Slot>>,
    /// Child-frame calls waiting for their result message: call id -> (frame key, reply).
    frame_pending: FramePending,
    frame_seq: Cell<u64>,
}

type Slot = Rc<RefCell<Option<Reply<String>>>>;
/// Child-frame call id -> (frame key, reply).
type FramePending = Rc<RefCell<HashMap<u64, (String, Reply<String>)>>>;

impl WebKit {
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
        self.fail_frames(|_| true);
    }

    /// Fails child-frame calls whose frame key matches (their document is gone).
    fn fail_frames(&self, gone: impl Fn(&str) -> bool) {
        let ids: Vec<u64> = self.frame_pending.borrow().iter().filter(|(_, (k, _))| gone(k)).map(|(id, _)| *id).collect();
        for id in ids {
            let entry = self.frame_pending.borrow_mut().remove(&id);
            if let Some((_, reply)) = entry {
                reply(Err(bridge_err(BridgeError::Navigated)));
            }
        }
    }

    /// Sends an operation to the frame agent of frame `to` through the top frame. The result arrives as
    /// a `pwwvframe` message (see `connect`).
    fn frame_op(&self, to: &str, mut op: serde_json::Value, reply: Reply<String>) {
        let cid = self.frame_seq.get() + 1;
        self.frame_seq.set(cid);
        op["t"] = "call".into();
        op["to"] = to.into();
        op["cid"] = cid.into();
        self.frame_pending.borrow_mut().insert(cid, (to.to_string(), reply));
        let pending = self.frame_pending.clone();
        self.bridge.run_async_with_args(
            World::Isolated,
            "const f=globalThis.__pwwvFrame;if(!f||!f.route)return 'none';f.route(JSON.parse(m));return 'ok';",
            &[("m", &op.to_string())],
            move |r| {
                let err = match r {
                    Ok(s) if s == "ok" => return,
                    Ok(_) => "the frame agent is not installed in this document".to_string(),
                    Err(e) => bridge_err(e),
                };
                let entry = pending.borrow_mut().remove(&cid);
                if let Some((_, reply)) = entry {
                    reply(Err(err));
                }
            },
        );
    }

    fn on_frame_message(&self, text: &str) {
        if crate::agent::conn::debug() {
            eprintln!("[pwwv] frame message {}", &text[..text.len().min(300)]);
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return };
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match v["t"].as_str() {
            Some("result") => {
                let Some(cid) = v["cid"].as_u64() else { return };
                let entry = self.frame_pending.borrow_mut().remove(&cid);
                let Some((_, reply)) = entry else { return };
                if v["gone"].as_u64().is_some() {
                    reply(Err(bridge_err(BridgeError::Navigated)));
                } else if let Some(e) = v["err"].as_str() {
                    reply(Err(e.to_string()));
                } else {
                    reply(Ok(s("ok")));
                }
            }
            Some("frame") => {
                let key = s("key");
                if key.is_empty() {
                    return;
                }
                if v["state"] == "attached" {
                    // A new document in this frame: calls into it or its children cannot finish.
                    let prefix = format!("{key}.");
                    self.fail_frames(|k| k == key || k.starts_with(&prefix));
                }
                self.shared.on_backend_event(BackendEvent::Frame {
                    key,
                    parent: s("parent"),
                    url: s("url"),
                    name: s("name"),
                    state: s("state"),
                });
            }
            Some("detached") => {
                let key = s("key");
                let prefix = format!("{key}.");
                self.fail_frames(|k| k == key || k.starts_with(&prefix));
                self.shared.on_backend_event(BackendEvent::FrameDetached { key });
            }
            _ => {}
        }
    }
}

/// A random token for the frame agent's messages (std's hasher keys come from the OS).
fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

impl crate::Attachable for WebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, Error> {
        attach(core, self)
    }
}

impl crate::Attachable for crate::RawWebKitWebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, Error> {
        if self.0.is_null() {
            return Err(Error::Unsupported("null WebKitWebView pointer"));
        }
        // SAFETY: the caller promises a live WebKitWebView on this (GTK main) thread; from_glib_none
        // takes a new reference, so the wrapper keeps it alive independently of the caller's binding.
        let wv: WebView = unsafe { glib::translate::from_glib_none(self.0 as *mut webkit2gtk::ffi::WebKitWebView) };
        attach(core, &wv)
    }
}

/// Attaches to a WebKitGTK webview as a new page of `core`. Must run on the GTK main thread.
pub fn attach(core: &Arc<Core>, webview: &WebView) -> Result<u64, Error> {
    let bridge = Bridge::install(webview, BridgeOptions { name: "pwwv", payload: INJECTED });
    let ucm = webview.user_content_manager().ok_or(Error::Unsupported("webview has no user content manager"))?;
    ucm.register_script_message_handler("pwwvpage");
    ucm.add_script(&UserScript::new(
        &super::PAGE_HOOKS.replace("__POST__", "globalThis.webkit&&webkit.messageHandlers&&webkit.messageHandlers.pwwvpage"),
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
    // Child frames: the frame agent in the bridge's world of every frame, and its main-world half.
    let token = serde_json::Value::String(random_token()).to_string();
    let boot = format!("{}\n{}", playwright_webview_bridge::shim_source("pwwv"), INJECTED);
    ucm.register_script_message_handler_in_world("pwwvframe", "pwwv");
    ucm.add_script(&UserScript::for_world(
        &FRAME_AGENT.replace("__TOKEN__", &token).replace("__BOOT__", &boot),
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        "pwwv",
        &[],
        &[],
    ));
    ucm.add_script(&UserScript::new(
        &FRAME_MAIN.replace("__TOKEN__", &token),
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));

    let ui = ui::Ui::new(|f| glib::MainContext::default().invoke(f));
    let (w, h) = (webview.allocated_width(), webview.allocated_height());
    let loading = webview.is_loading();
    let initial = PageState {
        url: webview.uri().map(|u| u.to_string()).unwrap_or_else(|| "about:blank".into()),
        dcl: !loading,
        load: !loading,
        viewport: (w.max(1), h.max(1)),
        ..Default::default()
    };
    let version = unsafe {
        format!(
            "{}.{}.{}",
            webkit2gtk::ffi::webkit_get_major_version(),
            webkit2gtk::ffi::webkit_get_minor_version(),
            webkit2gtk::ffi::webkit_get_micro_version()
        )
    };
    collect_script_results(webview);
    let wv = webview.clone();
    core.add_page(ui, "webkit", version, initial, move |shared| {
        let b = Rc::new(WebKit {
            bridge,
            webview: wv.clone(),
            shared: shared.clone(),
            dialog: RefCell::new(None),
            clock: Cell::new(1),
            focused: Cell::new(false),
            init_scripts: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            frame_pending: Rc::new(RefCell::new(HashMap::new())),
            frame_seq: Cell::new(0),
        });
        connect(&b, &ucm);
        ui::set_backend(b);
    })
}

fn connect(b: &Rc<WebKit>, ucm: &webkit2gtk::UserContentManager) {
    let wv = &b.webview;
    let s = b.shared.clone();
    let weak = Rc::downgrade(b);
    wv.connect_load_changed(move |wv, ev| match ev {
        LoadEvent::Committed => {
            if let Some(b) = weak.upgrade() {
                b.fail_pending();
            }
            s.on_backend_event(BackendEvent::Committed { url: wv.uri().map(|u| u.to_string()).unwrap_or_default() })
        }
        LoadEvent::Finished => s.on_backend_event(BackendEvent::Load),
        _ => {}
    });
    let s = b.shared.clone();
    wv.connect_load_failed(move |_, _, uri, err| {
        if !err.matches(webkit2gtk::NetworkError::Cancelled) && !err.matches(webkit2gtk::PolicyError::FrameLoadInterruptedByPolicyChange) {
            s.on_backend_event(BackendEvent::NavigationFailed { url: uri.to_string(), error: err.message().to_string() });
        }
        false
    });
    let weak = Rc::downgrade(b);
    wv.connect_script_dialog(move |_, d| {
        let Some(b) = weak.upgrade() else { return false };
        let kind = match d.dialog_type() {
            ScriptDialogType::Alert => "alert",
            ScriptDialogType::Confirm => "confirm",
            ScriptDialogType::Prompt => "prompt",
            ScriptDialogType::BeforeUnloadConfirm => "beforeunload",
            _ => "alert",
        };
        let message = d.message().map(|m| m.to_string()).unwrap_or_default();
        let default_value =
            if kind == "prompt" { d.prompt_get_default_text().map(|t| t.to_string()).unwrap_or_default() } else { String::new() };
        *b.dialog.borrow_mut() = Some(d.clone());
        b.shared.on_backend_event(BackendEvent::Dialog { kind, message, default_value });
        true
    });
    let s = b.shared.clone();
    wv.connect_web_process_terminated(move |_, _| s.on_backend_event(BackendEvent::Crashed));
    let s = b.shared.clone();
    wv.connect_close(move |_| s.on_backend_event(BackendEvent::Closed));
    let s = b.shared.clone();
    wv.connect_destroy(move |_| s.on_backend_event(BackendEvent::Closed));
    let weak = Rc::downgrade(b);
    ucm.connect_script_message_received(Some("pwwvframe"), move |_, msg| {
        let (Some(b), Some(text)) = (weak.upgrade(), msg.js_value().map(|v| v.to_str().to_string())) else { return };
        b.on_frame_message(&text);
    });
    let s = b.shared.clone();
    ucm.connect_script_message_received(Some("pwwvpage"), move |_, msg| {
        let Some(text) = msg.js_value().map(|v| v.to_str().to_string()) else { return };
        if text.contains(r#""e":"dcl""#) {
            s.on_backend_event(BackendEvent::DomContentLoaded);
        } else {
            s.on_backend_event(BackendEvent::Page(text));
        }
    });
}

unsafe extern "C" {
    fn webkit_web_view_get_javascript_global_context(web_view: *mut webkit2gtk::ffi::WebKitWebView) -> *mut std::ffi::c_void;
    fn JSGarbageCollect(ctx: *mut std::ffi::c_void);
}

/// Every script result reaches the app process as a JavaScript value in WebKit's shared context, and
/// is only freed when that context's garbage collector runs. Driven by nothing but these small values,
/// it rarely does, and the app grows by a few hundred bytes per command. Collect every few seconds
/// while the webview lives; the context holds only those values, so a collection is cheap.
fn collect_script_results(webview: &WebView) {
    let weak = webview.downgrade();
    glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
        let Some(wv) = weak.upgrade() else { return glib::ControlFlow::Break };
        // SAFETY: wv is a live WebKitWebView on its own (main) thread; the context belongs to WebKit
        // and stays valid while the process runs.
        unsafe {
            let ctx = webkit_web_view_get_javascript_global_context(wv.to_glib_none().0);
            if !ctx.is_null() {
                JSGarbageCollect(ctx);
            }
        }
        glib::ControlFlow::Continue
    });
}

fn bridge_err(e: BridgeError) -> String {
    match e {
        BridgeError::Navigated => "Execution context was destroyed, most likely because of a navigation".into(),
        BridgeError::Script(m) | BridgeError::Webview(m) => m,
    }
}

impl Backend for WebKit {
    fn call(&self, method: &str, args_json: &str, reply: Reply<String>) {
        let dbg = crate::agent::conn::debug().then(|| format!("{method} {}", &args_json[..args_json.len().min(200)]));
        let slot = self.track(reply);
        self.bridge.call(method, args_json, move |r| {
            if let Some(d) = dbg {
                eprintln!("[pwwv] call {d} -> {:?}", r.as_ref().map(|s| &s[..s.len().min(300)]));
            }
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
        self.webview.load_uri(url);
    }

    fn reload(&self) {
        self.webview.reload();
    }

    fn history(&self, delta: i32) -> bool {
        match delta {
            -1 if self.webview.can_go_back() => {
                self.webview.go_back();
                true
            }
            1 if self.webview.can_go_forward() => {
                self.webview.go_forward();
                true
            }
            _ => false,
        }
    }

    fn screenshot(&self, full_page: bool, clip: Option<[f64; 4]>, reply: Reply<Vec<u8>>) {
        let region = if full_page { SnapshotRegion::FullDocument } else { SnapshotRegion::Visible };
        let zoom = self.webview.zoom_level();
        self.webview.snapshot(region, SnapshotOptions::NONE, None::<&gio::Cancellable>, move |r| {
            reply(r.map_err(|e| e.message().to_string()).and_then(|s| encode_png(&s, clip, zoom)));
        });
    }

    fn input(&self, ev: InputEvent) {
        if !self.focused.get() {
            self.focused.set(true);
            focus_toplevel(&self.webview);
        }
        unsafe { self.synthesize(ev) };
    }

    fn viewport(&self) -> (i32, i32) {
        (self.webview.allocated_width(), self.webview.allocated_height())
    }

    fn is_loading(&self) -> bool {
        self.webview.is_loading()
    }

    fn set_viewport(&self, width: i32, height: i32) {
        let (cw, ch) = self.viewport();
        if let Some(top) = self.webview.toplevel().and_then(|t| t.downcast::<gtk::Window>().ok()) {
            let (tw, th) = top.size();
            top.resize((tw + width - cw).max(1), (th + height - ch).max(1));
        }
        self.webview.set_size_request(width, height);
    }

    fn add_init_script(&self, id: u64, source: &str) {
        if let Some(ucm) = self.webview.user_content_manager() {
            let script = UserScript::new(source, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]);
            ucm.add_script(&script);
            self.init_scripts.borrow_mut().push((id, script));
        }
    }

    fn remove_init_script(&self, id: u64) {
        let mut scripts = self.init_scripts.borrow_mut();
        if let (Some(i), Some(ucm)) = (scripts.iter().position(|(x, _)| *x == id), self.webview.user_content_manager()) {
            ucm.remove_script(&scripts.remove(i).1);
        }
    }

    fn answer_dialog(&self, accept: bool, prompt_text: Option<String>) {
        if let Some(d) = self.dialog.borrow_mut().take() {
            match d.dialog_type() {
                ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => d.confirm_set_confirmed(accept),
                ScriptDialogType::Prompt if accept => {
                    let text = prompt_text.unwrap_or_else(|| d.prompt_get_default_text().map(|t| t.to_string()).unwrap_or_default());
                    d.prompt_set_text(&text);
                }
                _ => {}
            }
            d.close();
        }
    }

    fn close(&self) {
        self.webview.try_close();
    }

    fn frame_call(&self, frame: &str, method: &str, args_json: &str, reply: Reply<String>) {
        self.frame_op(
            frame,
            serde_json::json!({ "op": "call", "m": method, "a": if args_json.is_empty() { "null" } else { args_json } }),
            reply,
        );
    }

    fn frame_eval(&self, frame: &str, body: String, args_json: String, reply: Reply<String>) {
        self.frame_op(frame, serde_json::json!({ "op": "main", "body": body, "args": args_json }), reply);
    }

    fn frame_origin(&self, parent: &str, child: &str, reply: Reply<String>) {
        self.frame_op(parent, serde_json::json!({ "op": "origin", "child": child }), reply);
    }

    fn cookies(&self, urls: Vec<String>, reply: Reply<Vec<NetCookie>>) {
        let Some(cm) = cookie_manager(&self.webview) else { return reply(Err(NO_STORE.into())) };
        if urls.is_empty() {
            return all_cookies(&cm, reply);
        }
        // One lookup per url, in turn; the same cookie can match several.
        fn next(cm: webkit2gtk::CookieManager, mut urls: Vec<String>, mut acc: Vec<NetCookie>, reply: Reply<Vec<NetCookie>>) {
            let Some(url) = urls.pop() else { return reply(Ok(acc)) };
            let cm2 = cm.clone();
            cm.cookies(&url, None::<&gio::Cancellable>, move |r| match r {
                Ok(list) => {
                    for c in list {
                        let c = from_soup(c);
                        if !acc.iter().any(|a| a.name == c.name && a.domain == c.domain && a.path == c.path) {
                            acc.push(c);
                        }
                    }
                    next(cm2, urls, acc, reply)
                }
                Err(e) => reply(Err(e.message().to_string())),
            });
        }
        let mut urls = urls;
        urls.reverse();
        next(cm, urls, Vec::new(), reply);
    }

    fn add_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        let Some(cm) = cookie_manager(&self.webview) else { return reply(Err(NO_STORE.into())) };
        each_cookie(cm, cookies, false, reply);
    }

    fn delete_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        let Some(cm) = cookie_manager(&self.webview) else { return reply(Err(NO_STORE.into())) };
        each_cookie(cm, cookies, true, reply);
    }

    fn clear_cookies(&self, reply: Reply<()>) {
        use webkit2gtk::WebsiteDataManagerExtManual;
        let Some(m) = self.webview.website_data_manager() else { return reply(Err(NO_STORE.into())) };
        // The callback runs on this (main) thread; the guard only satisfies the Send bound.
        let reply = glib::thread_guard::ThreadGuard::new(reply);
        m.clear(webkit2gtk::WebsiteDataTypes::COOKIES, glib::TimeSpan(0), None::<&gio::Cancellable>, move |r| {
            (reply.into_inner())(r.map_err(|e| e.message().to_string()))
        });
    }
}

const FRAME_AGENT: &str = include_str!("frames.js");
const FRAME_MAIN: &str = include_str!("frames_main.js");

const NO_STORE: &str = "this webview has no cookie store (no website data manager)";

fn cookie_manager(wv: &WebView) -> Option<webkit2gtk::CookieManager> {
    wv.website_data_manager().and_then(|m| m.cookie_manager())
}

fn from_soup(mut c: soup::Cookie) -> NetCookie {
    NetCookie {
        name: c.name().map(|s| s.to_string()).unwrap_or_default(),
        value: c.value().map(|s| s.to_string()).unwrap_or_default(),
        domain: c.domain().map(|s| s.to_string()).unwrap_or_default(),
        path: c.path().map(|s| s.to_string()).unwrap_or_else(|| "/".into()),
        expires: c.expires().map(|d| d.to_unix() as f64).unwrap_or(-1.0),
        http_only: c.is_http_only(),
        secure: c.is_secure(),
        same_site: match c.same_site_policy() {
            soup::SameSitePolicy::Strict => "Strict",
            soup::SameSitePolicy::Lax => "Lax",
            _ => "None",
        },
    }
}

fn to_soup(c: &NetCookie) -> soup::Cookie {
    let mut s = soup::Cookie::new(&c.name, &c.value, &c.domain, &c.path, -1);
    if c.expires > 0.0
        && let Ok(d) = glib::DateTime::from_unix_utc(c.expires as i64)
    {
        s.set_expires(&d);
    }
    s.set_http_only(c.http_only);
    s.set_secure(c.secure);
    s.set_same_site_policy(match c.same_site {
        "Strict" => soup::SameSitePolicy::Strict,
        "Lax" => soup::SameSitePolicy::Lax,
        _ => soup::SameSitePolicy::None,
    });
    s
}

/// Adds (or deletes) cookies one after another; the cookie manager's calls are asynchronous.
fn each_cookie(cm: webkit2gtk::CookieManager, mut cookies: Vec<NetCookie>, delete: bool, reply: Reply<()>) {
    let Some(c) = cookies.pop() else { return reply(Ok(())) };
    let cm2 = cm.clone();
    let done = move |r: Result<(), glib::Error>| match r {
        Ok(()) => each_cookie(cm2, cookies, delete, reply),
        Err(e) => reply(Err(e.message().to_string())),
    };
    let mut sc = to_soup(&c);
    if delete {
        cm.delete_cookie(&mut sc, None::<&gio::Cancellable>, done);
    } else {
        cm.add_cookie(&mut sc, None::<&gio::Cancellable>, done);
    }
}

/// Every cookie in the store. `webkit_cookie_manager_get_all_cookies` is WebKitGTK 2.42+, newer than
/// the version this crate links against, so it is looked up at run time.
fn all_cookies(cm: &webkit2gtk::CookieManager, reply: Reply<Vec<NetCookie>>) {
    use std::ffi::{c_char, c_void};
    type Start = unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        Option<unsafe extern "C" fn(*mut gobject_sys::GObject, *mut c_void, *mut c_void)>,
        *mut c_void,
    );
    type Finish = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut glib_sys::GError) -> *mut glib_sys::GList;
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    // SAFETY: dlsym with RTLD_DEFAULT (null) only looks symbols up; the types match the WebKitGTK API.
    let (start, finish) = unsafe {
        (
            dlsym(std::ptr::null_mut(), c"webkit_cookie_manager_get_all_cookies".as_ptr()),
            dlsym(std::ptr::null_mut(), c"webkit_cookie_manager_get_all_cookies_finish".as_ptr()),
        )
    };
    if start.is_null() || finish.is_null() {
        return reply(Err("listing every cookie needs WebKitGTK 2.42 or newer; pass urls to cookies()".into()));
    }
    let (start, finish): (Start, Finish) =
        unsafe { (std::mem::transmute::<*mut c_void, Start>(start), std::mem::transmute::<*mut c_void, Finish>(finish)) };
    struct Pending {
        finish: Finish,
        reply: Reply<Vec<NetCookie>>,
    }
    unsafe extern "C" fn done(source: *mut gobject_sys::GObject, res: *mut c_void, data: *mut c_void) {
        // SAFETY: data is the Box leaked below, given back exactly once by GIO.
        let p = unsafe { Box::from_raw(data as *mut Pending) };
        let mut err: *mut glib_sys::GError = std::ptr::null_mut();
        let list = unsafe { (p.finish)(source as *mut c_void, res, &mut err) };
        if !err.is_null() {
            let e: glib::Error = unsafe { glib::translate::from_glib_full(err) };
            return (p.reply)(Err(e.message().to_string()));
        }
        // Transfer full: a GList of SoupCookie boxed values.
        let cookies: Vec<soup::Cookie> = unsafe { glib::translate::FromGlibPtrContainer::from_glib_full(list) };
        (p.reply)(Ok(cookies.into_iter().map(from_soup).collect()))
    }
    let data = Box::into_raw(Box::new(Pending { finish, reply })) as *mut c_void;
    let cm_ptr: *mut webkit2gtk::ffi::WebKitCookieManager = cm.to_glib_none().0;
    // SAFETY: a live cookie manager on its own (main) thread; the callback frees `data`.
    unsafe { start(cm_ptr as *mut c_void, std::ptr::null_mut(), Some(done), data) };
}

use webkit2gtk::gio;

fn encode_png(surface: &cairo::Surface, clip: Option<[f64; 4]>, zoom: f64) -> Result<Vec<u8>, String> {
    let img = cairo::ImageSurface::try_from(surface.clone()).map_err(|_| "snapshot is not an image surface".to_string())?;
    let mut out = Vec::new();
    match clip {
        None => img.write_to_png(&mut out).map_err(|e| e.to_string())?,
        Some([x, y, w, h]) => {
            let (sx, sy) = img.device_scale();
            let (pw, ph) = ((w * zoom * sx).round().max(1.0) as i32, (h * zoom * sy).round().max(1.0) as i32);
            let dst = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph).map_err(|e| e.to_string())?;
            {
                let cr = cairo::Context::new(&dst).map_err(|e| e.to_string())?;
                cr.scale(sx, sy);
                cr.set_source_surface(&img, -x * zoom, -y * zoom).map_err(|e| e.to_string())?;
                cr.paint().map_err(|e| e.to_string())?;
            }
            dst.write_to_png(&mut out).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

fn focus_toplevel(wv: &WebView) {
    if let Some(top) = wv.toplevel()
        && let Some(win) = top.window()
    {
        unsafe {
            let ev = gs::gdk_event_new(gs::GDK_FOCUS_CHANGE);
            let f = ev as *mut gs::GdkEventFocus;
            let wptr: *mut gs::GdkWindow = win.to_glib_none().0;
            (*f).window = gobject_sys::g_object_ref(wptr as *mut _) as *mut gs::GdkWindow;
            (*f).send_event = 1;
            (*f).in_ = 1;
            gtk_sys::gtk_widget_send_focus_change(top.to_glib_none().0, ev);
            gs::gdk_event_free(ev);
        }
    }
    wv.grab_focus();
}

fn gdk_state(m: u32) -> u32 {
    let mut s = 0;
    if m & modifiers::SHIFT != 0 {
        s |= gs::GDK_SHIFT_MASK;
    }
    if m & modifiers::CONTROL != 0 {
        s |= gs::GDK_CONTROL_MASK;
    }
    if m & modifiers::ALT != 0 {
        s |= gs::GDK_MOD1_MASK;
    }
    if m & modifiers::META != 0 {
        s |= gs::GDK_SUPER_MASK | gs::GDK_META_MASK;
    }
    s
}

fn button_number(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 3,
    }
}

fn button_mask(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => gs::GDK_BUTTON1_MASK,
        MouseButton::Middle => gs::GDK_BUTTON2_MASK,
        MouseButton::Right => gs::GDK_BUTTON3_MASK,
    }
}

thread_local! {
    static PRESSED: Cell<u32> = const { Cell::new(0) };
}

/// GDK keyval for a DOM key value.
fn keyval(k: &KeyDef) -> u32 {
    let named = match k.key.as_str() {
        "Enter" => 0xff0d,
        "Tab" => 0xff09,
        "Backspace" => 0xff08,
        "Escape" => 0xff1b,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "End" => 0xff57,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "ArrowLeft" => 0xff51,
        "ArrowUp" => 0xff52,
        "ArrowRight" => 0xff53,
        "ArrowDown" => 0xff54,
        "Shift" => 0xffe1,
        "Control" => 0xffe3,
        "Alt" => 0xffe9,
        "Meta" => 0xffeb,
        "CapsLock" => 0xffe5,
        "ContextMenu" => 0xff67,
        " " => 0x20,
        k if k.len() > 1 && k.starts_with('F') && k[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n)) => {
            0xffbe + k[1..].parse::<u32>().unwrap() - 1
        }
        _ => 0,
    };
    if named != 0 {
        return named;
    }
    let mut chars = k.key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => unsafe { gs::gdk_unicode_to_keyval(c as u32) },
        _ => 0xffffff,
    }
}

fn hardware_keycode(display: *mut gs::GdkDisplay, kv: u32) -> u16 {
    unsafe {
        let keymap = gs::gdk_keymap_get_for_display(display);
        let mut keys: *mut gs::GdkKeymapKey = std::ptr::null_mut();
        let mut n: i32 = 0;
        if keymap.is_null() || gs::gdk_keymap_get_entries_for_keyval(keymap, kv, &mut keys, &mut n) == 0 || n == 0 {
            return 0;
        }
        let code = (*keys).keycode as u16;
        glib_sys::g_free(keys as *mut _);
        code
    }
}

impl WebKit {
    fn tick(&self, extra: u32) -> u32 {
        let t = self.clock.get().wrapping_add(16 + extra);
        self.clock.set(t);
        t
    }

    /// Builds a GDK event aimed at the webview's window and runs it through gtk_main_do_event.
    unsafe fn synthesize(&self, ev: InputEvent) {
        unsafe {
            let widget: *mut gtk_sys::GtkWidget = self.webview.upcast_ref::<gtk::Widget>().to_glib_none().0;
            let window = gtk_sys::gtk_widget_get_window(widget);
            if window.is_null() {
                return;
            }
            let display = gs::gdk_window_get_display(window);
            let seat = gs::gdk_display_get_default_seat(display);
            let pointer = gs::gdk_seat_get_pointer(seat);
            let keyboard = gs::gdk_seat_get_keyboard(seat);
            let zoom = self.webview.zoom_level();
            let (mut ox, mut oy) = (0i32, 0i32);
            gs::gdk_window_get_origin(window, &mut ox, &mut oy);
            let pressed = PRESSED.with(|p| p.get());
            let raw = match ev {
                InputEvent::MouseMove { x, y, modifiers } => {
                    let e = gs::gdk_event_new(gs::GDK_MOTION_NOTIFY);
                    let m = e as *mut gs::GdkEventMotion;
                    (*m).time = self.tick(0);
                    (*m).x = x * zoom;
                    (*m).y = y * zoom;
                    (*m).x_root = ox as f64 + x * zoom;
                    (*m).y_root = oy as f64 + y * zoom;
                    (*m).state = gdk_state(modifiers) | pressed;
                    (*m).device = pointer;
                    e
                }
                InputEvent::MouseDown { x, y, button, click_count, modifiers }
                | InputEvent::MouseUp { x, y, button, click_count, modifiers } => {
                    let down = matches!(ev, InputEvent::MouseDown { .. });
                    let e = gs::gdk_event_new(if down { gs::GDK_BUTTON_PRESS } else { gs::GDK_BUTTON_RELEASE });
                    let m = e as *mut gs::GdkEventButton;
                    (*m).time = self.tick(if down && click_count <= 1 { 2000 } else { 0 });
                    (*m).x = x * zoom;
                    (*m).y = y * zoom;
                    (*m).x_root = ox as f64 + x * zoom;
                    (*m).y_root = oy as f64 + y * zoom;
                    (*m).button = button_number(button);
                    (*m).state = gdk_state(modifiers) | pressed;
                    (*m).device = pointer;
                    PRESSED.with(|p| p.set(if down { pressed | button_mask(button) } else { pressed & !button_mask(button) }));
                    e
                }
                InputEvent::Wheel { x, y, dx, dy, modifiers } => {
                    let e = gs::gdk_event_new(gs::GDK_SCROLL);
                    let m = e as *mut gs::GdkEventScroll;
                    (*m).time = self.tick(0);
                    (*m).x = x * zoom;
                    (*m).y = y * zoom;
                    (*m).x_root = ox as f64 + x * zoom;
                    (*m).y_root = oy as f64 + y * zoom;
                    (*m).direction = gs::GDK_SCROLL_SMOOTH;
                    (*m).delta_x = dx / 40.0;
                    (*m).delta_y = dy / 40.0;
                    (*m).state = gdk_state(modifiers) | pressed;
                    (*m).device = pointer;
                    e
                }
                InputEvent::KeyDown { ref key, modifiers } | InputEvent::KeyUp { ref key, modifiers } => {
                    let down = matches!(ev, InputEvent::KeyDown { .. });
                    if !self.webview.has_focus() {
                        self.webview.grab_focus();
                    }
                    let e = gs::gdk_event_new(if down { gs::GDK_KEY_PRESS } else { gs::GDK_KEY_RELEASE });
                    let m = e as *mut gs::GdkEventKey;
                    let kv = keyval(key);
                    (*m).time = self.tick(0);
                    (*m).keyval = kv;
                    (*m).hardware_keycode = hardware_keycode(display, kv);
                    (*m).state = gdk_state(modifiers) | pressed;
                    (*m).is_modifier = (key.modifier != 0) as u32;
                    (*m).length = 0;
                    (*m).string = std::ptr::null_mut();
                    gs::gdk_event_set_device(e, keyboard);
                    e
                }
            };
            let any = raw as *mut gs::GdkEventAny;
            (*any).window = gobject_sys::g_object_ref(window as *mut _) as *mut gs::GdkWindow;
            (*any).send_event = 0;
            if !matches!(ev, InputEvent::KeyDown { .. } | InputEvent::KeyUp { .. }) {
                gs::gdk_event_set_device(raw, pointer);
                gs::gdk_event_set_source_device(raw, pointer);
            }
            gtk_sys::gtk_main_do_event(raw);
            gs::gdk_event_free(raw);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frame_scripts_have_each_placeholder_once() {
        // A placeholder in a comment would be replaced too and break the script.
        assert_eq!(super::FRAME_AGENT.matches("__TOKEN__").count(), 1);
        assert_eq!(super::FRAME_AGENT.matches("__BOOT__").count(), 1);
        assert_eq!(super::FRAME_MAIN.matches("__TOKEN__").count(), 1);
    }
}
