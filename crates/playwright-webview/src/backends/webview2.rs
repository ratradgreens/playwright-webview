//! WebView2 backend (Windows): scripts, input and screenshots through the Chrome DevTools Protocol
//! (`CallDevToolsProtocolMethod`), navigation, dialogs and crashes through WebView2's own events.
//! Work for the UI thread is posted to a message-only window created on that thread.

use crate::Error;
use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, Reply};
use crate::agent::{Core, INJECTED, PageState, Shared};
use playwright_webview_bridge::{Bridge, BridgeError, BridgeOptions, World};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, ContentLoadingEventHandler, DOMContentLoadedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, ProcessFailedEventHandler, ScriptDialogOpeningEventHandler,
    WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GA_ROOT, GetAncestor, GetWindowRect, HWND_MESSAGE, PostMessageW, RegisterClassW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WNDCLASSW,
};
use windows::core::{BOOL, HSTRING, Interface, PWSTR, w};

/// Binding the main-world hooks post through (console, page errors).
const PAGE_BINDING: &str = "__pwwvPage";

struct WebView2 {
    bridge: Bridge,
    webview: ICoreWebView2,
    controller: ICoreWebView2Controller,
    shared: Arc<Shared>,
    dialog: RefCell<Option<Dialog>>,
    loading: Cell<bool>,
    /// Mouse buttons held, as the DevTools Protocol's `buttons` bit mask.
    buttons: Cell<u32>,
    /// Our init script ids to WebView2's, which arrive asynchronously (None until then).
    init_scripts: Rc<RefCell<HashMap<u64, Option<String>>>>,
    /// Replies of in-flight page calls, failed at once when a new document commits.
    pending: RefCell<Vec<Slot>>,
}

struct Dialog {
    args: ICoreWebView2ScriptDialogOpeningEventArgs,
    deferral: ICoreWebView2Deferral,
    prompt: bool,
}

type Slot = Rc<RefCell<Option<Reply<String>>>>;

impl WebView2 {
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

    fn scale(&self) -> f64 {
        scale(&self.controller)
    }

    fn bounds(&self) -> RECT {
        bounds(&self.controller)
    }

    fn root_window(&self) -> Option<HWND> {
        let mut parent = HWND::default();
        unsafe { self.controller.ParentWindow(&mut parent) }.ok()?;
        let root = unsafe { GetAncestor(parent, GA_ROOT) };
        (!root.is_invalid()).then_some(root)
    }
}

/// Attaches to a WebView2 controller. Must run on the UI thread that created it.
pub fn attach(core: &Arc<Core>, controller: &ICoreWebView2Controller) -> Result<u64, Error> {
    let webview = unsafe { controller.CoreWebView2() }.map_err(win)?;
    dispatcher()?;
    let bridge = Bridge::install(&webview, BridgeOptions { name: "pwwv", payload: INJECTED }).map_err(|e| Error::Webview(e.to_string()))?;
    bridge.cdp("Runtime.addBinding", &json!({ "name": PAGE_BINDING }).to_string(), |_| {});
    // Keyboard and focus events reach the page without taking the desktop's focus.
    bridge.cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#, |_| {});
    let hooks = format!(
        "if(self===top){}",
        super::PAGE_HOOKS.replace("__POST__", &format!("globalThis.{PAGE_BINDING}&&{{postMessage:globalThis.{PAGE_BINDING}}}"))
    );
    unsafe {
        webview
            .AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(hooks),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
            )
            .map_err(win)?;
        webview.Settings().and_then(|s| s.SetAreDefaultScriptDialogsEnabled(false)).map_err(win)?;
    }

    let ui = ui::Ui::new(post);
    let mut source = PWSTR::null();
    let url = unsafe { webview.Source(&mut source) }.ok().map(|_| take_pwstr(source)).filter(|u| !u.is_empty());
    let version = browser_version(&webview).unwrap_or_default();
    let (w, h) = css_size(controller);
    let initial = PageState {
        url: url.unwrap_or_else(|| "about:blank".into()),
        dcl: true,
        load: true,
        viewport: (w.max(1), h.max(1)),
        ..Default::default()
    };
    let controller = controller.clone();
    core.add_page(ui, "chromium", version, initial, move |shared: Arc<Shared>| {
        let b = Rc::new(WebView2 {
            bridge,
            webview,
            controller,
            shared,
            dialog: RefCell::new(None),
            loading: Cell::new(false),
            buttons: Cell::new(0),
            init_scripts: Rc::default(),
            pending: RefCell::new(Vec::new()),
        });
        if let Err(e) = connect(&b) {
            eprintln!("[pwwv] cannot subscribe to WebView2 events: {e}");
        }
        ui::set_backend(b);
    })
}

fn scale(controller: &ICoreWebView2Controller) -> f64 {
    let mut s = 1.0;
    if let Ok(c3) = controller.cast::<ICoreWebView2Controller3>() {
        let _ = unsafe { c3.RasterizationScale(&mut s) };
    }
    if s > 0.0 { s } else { 1.0 }
}

fn bounds(controller: &ICoreWebView2Controller) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { controller.Bounds(&mut r) };
    r
}

/// The webview's size in CSS pixels.
fn css_size(controller: &ICoreWebView2Controller) -> (i32, i32) {
    let (r, s) = (bounds(controller), scale(controller));
    (((r.right - r.left) as f64 / s).round() as i32, ((r.bottom - r.top) as f64 / s).round() as i32)
}

fn browser_version(webview: &ICoreWebView2) -> Option<String> {
    let env = unsafe { webview.cast::<ICoreWebView2_2>().ok()?.Environment().ok()? };
    let mut v = PWSTR::null();
    unsafe { env.BrowserVersionString(&mut v) }.ok()?;
    Some(take_pwstr(v))
}

fn source(webview: &ICoreWebView2) -> String {
    let mut s = PWSTR::null();
    match unsafe { webview.Source(&mut s) } {
        Ok(()) => take_pwstr(s),
        Err(_) => String::new(),
    }
}

fn connect(b: &Rc<WebView2>) -> windows::core::Result<()> {
    let wv = &b.webview;
    let mut token = 0i64;
    unsafe {
        let weak = Rc::downgrade(b);
        wv.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                if let Some(b) = weak.upgrade() {
                    b.loading.set(true);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let weak = Rc::downgrade(b);
        wv.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                let Some(b) = weak.upgrade() else { return Ok(()) };
                let mut error_page = BOOL(0);
                if let Some(a) = args {
                    let _ = a.IsErrorPage(&mut error_page);
                }
                b.fail_pending();
                b.bridge.new_document();
                if !error_page.as_bool() {
                    b.shared.on_backend_event(BackendEvent::Committed { url: source(&b.webview) });
                }
                Ok(())
            })),
            &mut token,
        )?;
        if let Ok(wv2) = wv.cast::<ICoreWebView2_2>() {
            let s = b.shared.clone();
            wv2.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                    s.on_backend_event(BackendEvent::DomContentLoaded);
                    Ok(())
                })),
                &mut token,
            )?;
        }
        let weak = Rc::downgrade(b);
        wv.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let Some(b) = weak.upgrade() else { return Ok(()) };
                b.loading.set(false);
                let Some(args) = args else { return Ok(()) };
                let mut ok = BOOL(0);
                args.IsSuccess(&mut ok)?;
                if ok.as_bool() {
                    b.shared.on_backend_event(BackendEvent::Load);
                } else {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                    args.WebErrorStatus(&mut status)?;
                    if status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        b.shared
                            .on_backend_event(BackendEvent::NavigationFailed { url: source(&b.webview), error: net_error(status).into() });
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let weak = Rc::downgrade(b);
        wv.add_ScriptDialogOpening(
            &ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
                let (Some(b), Some(args)) = (weak.upgrade(), args) else { return Ok(()) };
                let mut k = COREWEBVIEW2_SCRIPT_DIALOG_KIND(0);
                args.Kind(&mut k)?;
                let kind = match k {
                    COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM => "confirm",
                    COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT => "prompt",
                    COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD => "beforeunload",
                    _ => "alert",
                };
                let mut m = PWSTR::null();
                args.Message(&mut m)?;
                let message = take_pwstr(m);
                let default_value = if kind == "prompt" {
                    let mut d = PWSTR::null();
                    args.DefaultText(&mut d)?;
                    take_pwstr(d)
                } else {
                    String::new()
                };
                let deferral = args.GetDeferral()?;
                *b.dialog.borrow_mut() = Some(Dialog { args, deferral, prompt: kind == "prompt" });
                b.shared.on_backend_event(BackendEvent::Dialog { kind, message, default_value });
                Ok(())
            })),
            &mut token,
        )?;
        let s = b.shared.clone();
        wv.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(0);
                if let Some(a) = args {
                    a.ProcessFailedKind(&mut kind)?;
                }
                if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                    || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                {
                    s.on_backend_event(BackendEvent::Crashed);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let s = b.shared.clone();
        wv.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                s.on_backend_event(BackendEvent::Closed);
                Ok(())
            })),
            &mut token,
        )?;
    }
    let s = b.shared.clone();
    b.bridge
        .subscribe("Runtime.bindingCalled", move |params| {
            let Ok(v) = serde_json::from_str::<Value>(params) else { return };
            if v["name"] != PAGE_BINDING {
                return;
            }
            // DOMContentLoaded comes from WebView2's own event.
            if let Some(text) = v["payload"].as_str()
                && !text.contains(r#""e":"dcl""#)
            {
                s.on_backend_event(BackendEvent::Page(text.to_string()));
            }
        })
        .map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))?;
    Ok(())
}

impl Backend for WebView2 {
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
        if let Err(e) = unsafe { self.webview.Navigate(&HSTRING::from(url)) } {
            self.shared.on_backend_event(BackendEvent::NavigationFailed { url: url.into(), error: e.message().to_string() });
        }
    }

    fn reload(&self) {
        let _ = unsafe { self.webview.Reload() };
    }

    fn history(&self, delta: i32) -> bool {
        let mut can = BOOL(0);
        unsafe {
            match delta {
                -1 if self.webview.CanGoBack(&mut can).is_ok() && can.as_bool() => self.webview.GoBack().is_ok(),
                1 if self.webview.CanGoForward(&mut can).is_ok() && can.as_bool() => self.webview.GoForward().is_ok(),
                _ => false,
            }
        }
    }

    fn screenshot(&self, full_page: bool, clip: Option<[f64; 4]>, reply: Reply<Vec<u8>>) {
        super::cdp::screenshot(&self.bridge, full_page, clip, reply, bridge_err);
    }

    fn input(&self, ev: InputEvent) {
        let (method, params) = super::cdp::command(ev, &self.buttons);
        self.bridge.cdp(method, &params.to_string(), |_| {});
    }

    fn viewport(&self) -> (i32, i32) {
        css_size(&self.controller)
    }

    fn is_loading(&self) -> bool {
        self.loading.get()
    }

    fn set_viewport(&self, width: i32, height: i32) {
        let (r, s) = (self.bounds(), self.scale());
        let (pw, ph) = ((width as f64 * s).round() as i32, (height as f64 * s).round() as i32);
        let (dw, dh) = (pw - (r.right - r.left), ph - (r.bottom - r.top));
        if let Some(root) = self.root_window() {
            let mut wr = RECT::default();
            unsafe {
                if GetWindowRect(root, &mut wr).is_ok() {
                    let _ = SetWindowPos(
                        root,
                        None,
                        0,
                        0,
                        (wr.right - wr.left + dw).max(1),
                        (wr.bottom - wr.top + dh).max(1),
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
        let _ = unsafe { self.controller.SetBounds(RECT { left: r.left, top: r.top, right: r.left + pw, bottom: r.top + ph }) };
    }

    fn add_init_script(&self, id: u64, source: &str) {
        self.init_scripts.borrow_mut().insert(id, None);
        let (map, wv) = (self.init_scripts.clone(), self.webview.clone());
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |r, script_id| {
            if r.is_ok() {
                let mut m = map.borrow_mut();
                match m.get_mut(&id) {
                    Some(slot) => *slot = Some(script_id),
                    // Removed before WebView2 answered.
                    None => unsafe {
                        let _ = wv.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(script_id));
                    },
                }
            }
            Ok(())
        }));
        let _ = unsafe { self.webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(source), &handler) };
    }

    fn remove_init_script(&self, id: u64) {
        if let Some(Some(script_id)) = self.init_scripts.borrow_mut().remove(&id) {
            let _ = unsafe { self.webview.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(script_id)) };
        }
    }

    fn answer_dialog(&self, accept: bool, prompt_text: Option<String>) {
        if let Some(d) = self.dialog.borrow_mut().take() {
            unsafe {
                if accept {
                    if d.prompt {
                        let text = match prompt_text {
                            Some(t) => t,
                            None => {
                                let mut p = PWSTR::null();
                                d.args.DefaultText(&mut p).map(|_| take_pwstr(p)).unwrap_or_default()
                            }
                        };
                        let _ = d.args.SetResultText(&HSTRING::from(text));
                    }
                    let _ = d.args.Accept();
                }
                let _ = d.deferral.Complete();
            }
        }
    }

    fn close(&self) {
        match self.root_window() {
            Some(root) => unsafe {
                let _ = PostMessageW(Some(root), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            None => self.shared.on_backend_event(BackendEvent::Closed),
        }
    }
}

fn net_error(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "net::ERR_NAME_NOT_RESOLVED",
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "net::ERR_TIMED_OUT",
        // WebView2 reports a refused connection as CANNOT_CONNECT.
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT => "net::ERR_CONNECTION_REFUSED",
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => "net::ERR_ADDRESS_UNREACHABLE",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED => "net::ERR_CONNECTION_ABORTED",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => "net::ERR_CONNECTION_RESET",
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "net::ERR_INTERNET_DISCONNECTED",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT => "net::ERR_CERT_INVALID",
        _ => "net::ERR_FAILED",
    }
}

fn bridge_err(e: BridgeError) -> String {
    match e {
        BridgeError::Navigated => "Execution context was destroyed, most likely because of a navigation".into(),
        BridgeError::Script(m) | BridgeError::Webview(m) => m,
    }
}

fn win(e: windows::core::Error) -> Error {
    Error::Webview(e.message().to_string())
}

// UI-thread dispatch: tasks wait in a queue and a message to a message-only window runs them.

static QUEUE: Mutex<VecDeque<ui::Task>> = Mutex::new(VecDeque::new());
static WINDOW: AtomicIsize = AtomicIsize::new(0);
const WM_RUN: u32 = WM_APP + 0x7077;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_RUN {
        loop {
            let task = QUEUE.lock().unwrap_or_else(|p| p.into_inner()).pop_front();
            match task {
                Some(t) => t(),
                None => break,
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn dispatcher() -> Result<(), Error> {
    if WINDOW.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    unsafe {
        let instance = GetModuleHandleW(None).map_err(win)?;
        let class = w!("PlaywrightWebviewDispatch");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        // Fails harmlessly when the class already exists.
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
        .map_err(win)?;
        WINDOW.store(hwnd.0 as isize, Ordering::Release);
    }
    Ok(())
}

fn post(task: ui::Task) {
    QUEUE.lock().unwrap_or_else(|p| p.into_inner()).push_back(task);
    let hwnd = HWND(WINDOW.load(Ordering::Acquire) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_RUN, WPARAM(0), LPARAM(0));
    }
}
