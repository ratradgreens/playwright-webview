//! WebKitGTK backend (Linux): webkit2gtk 4.1 API through the webkit2gtk crate, input through
//! synthesized GDK events, screenshots through webkit_web_view_get_snapshot.

use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, KeyDef, MouseButton, Reply, modifiers};
use crate::Error;
use crate::agent::{Core, INJECTED, PageState, Shared};
use gdk_sys as gs;
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use javascriptcore::ValueExt;
use playwright_webview_bridge::Bridge;
use playwright_webview_bridge::{BridgeError, BridgeOptions, World};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::{
    LoadEvent, ScriptDialog, ScriptDialogType, SnapshotOptions, SnapshotRegion, UserContentInjectedFrames, UserScript,
    UserScriptInjectionTime, WebView,
};
use webkit2gtk::{UserContentManagerExt, WebViewExt};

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
}

type Slot = Rc<RefCell<Option<Reply<String>>>>;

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
    }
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
