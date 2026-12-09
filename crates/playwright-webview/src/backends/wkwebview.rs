//! WKWebView backend (macOS). Page calls go through the bridge's named content world. Navigation and
//! dialog events come from proxies that wrap the app's (wry's) navigation and UI delegates and forward
//! everything else to them. Input is synthesized `NSEvent`s sent straight to the webview, screenshots
//! use `takeSnapshotWithConfiguration`.

use crate::Error;
use crate::agent::ui::{self, Backend, BackendEvent, InputEvent, KeyDef, MouseButton, Reply, modifiers};
use crate::agent::{Core, INJECTED, PageState, Shared};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, NSObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSScreen};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGEvent, CGEventField, CGScrollEventUnit};
use objc2_foundation::{
    NSBundle, NSDictionary, NSError, NSNotification, NSNotificationCenter, NSObjectProtocol, NSProcessInfo, NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKFrameInfo, WKNavigation, WKNavigationDelegate, WKSnapshotConfiguration, WKUIDelegate, WKUserScript, WKUserScriptInjectionTime,
    WKWebView,
};
use playwright_webview_bridge::{Bridge, BridgeError, BridgeOptions, World};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::Arc;

enum Dialog {
    Alert(RcBlock<dyn Fn()>),
    Confirm(RcBlock<dyn Fn(Bool)>),
    Prompt(RcBlock<dyn Fn(*mut NSString)>, String),
}

impl Dialog {
    fn answer(self, accept: bool, text: Option<String>) {
        match self {
            Dialog::Alert(b) => b.call(()),
            Dialog::Confirm(b) => b.call((Bool::new(accept),)),
            Dialog::Prompt(b, default) => {
                if accept {
                    let s = NSString::from_str(&text.unwrap_or(default));
                    b.call((Retained::as_ptr(&s) as *mut NSString,));
                } else {
                    b.call((std::ptr::null_mut(),));
                }
            }
        }
    }
}

type Slot = Rc<RefCell<Option<Reply<String>>>>;

struct Mac {
    me: Weak<Mac>,
    bridge: Bridge,
    webview: Retained<WKWebView>,
    shared: Arc<Shared>,
    mtm: MainThreadMarker,
    dialog: RefCell<Option<Dialog>>,
    init_scripts: RefCell<Vec<(u64, Retained<WKUserScript>)>>,
    pending: RefCell<Vec<Slot>>,
    /// Mouse buttons held down (bit per button), so moves become drags.
    buttons: Cell<u32>,
    focused: Cell<bool>,
    event_number: Cell<isize>,
    _proxies: [Retained<Proxy>; 2],
    _close_observer: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

pub struct ProxyIvars {
    inner: Option<Retained<AnyObject>>,
    backend: RefCell<Weak<Mac>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PlaywrightWebviewDelegateProxy"]
    #[ivars = ProxyIvars]
    struct Proxy;

    impl Proxy {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, sel: Sel) -> bool {
            let mine: bool = unsafe { msg_send![super(self), respondsToSelector: sel] };
            mine || self.inner_for(sel).is_some()
        }

        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _sel: Sel) -> *mut AnyObject {
            self.ivars().inner.as_ref().map_or(std::ptr::null_mut(), |i| Retained::as_ptr(i) as *mut AnyObject)
        }
    }

    unsafe impl NSObjectProtocol for Proxy {}

    unsafe impl WKNavigationDelegate for Proxy {
        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, wv: &WKWebView, nav: *mut WKNavigation) {
            if let Some(i) = self.inner_for(sel!(webView:didCommitNavigation:)) {
                let _: () = unsafe { msg_send![i, webView: wv, didCommitNavigation: nav] };
            }
            if let Some(b) = self.backend() {
                b.fail_pending();
                b.shared.on_backend_event(BackendEvent::Committed { url: url_of(wv) });
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, wv: &WKWebView, nav: *mut WKNavigation) {
            if let Some(i) = self.inner_for(sel!(webView:didFinishNavigation:)) {
                let _: () = unsafe { msg_send![i, webView: wv, didFinishNavigation: nav] };
            }
            if let Some(b) = self.backend() {
                b.shared.on_backend_event(BackendEvent::Load);
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, wv: &WKWebView, nav: *mut WKNavigation, error: &NSError) {
            if let Some(i) = self.inner_for(sel!(webView:didFailProvisionalNavigation:withError:)) {
                let _: () = unsafe { msg_send![i, webView: wv, didFailProvisionalNavigation: nav, withError: error] };
            }
            if let Some(b) = self.backend()
                && !cancelled(error)
            {
                let url = failing_url(error).unwrap_or_else(|| url_of(wv));
                b.shared.on_backend_event(BackendEvent::NavigationFailed { url, error: error.localizedDescription().to_string() });
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, wv: &WKWebView, nav: *mut WKNavigation, error: &NSError) {
            if let Some(i) = self.inner_for(sel!(webView:didFailNavigation:withError:)) {
                let _: () = unsafe { msg_send![i, webView: wv, didFailNavigation: nav, withError: error] };
            }
            // The document committed; a failure afterwards (a stopped load) still ends the load.
            if let Some(b) = self.backend() {
                b.shared.on_backend_event(BackendEvent::Load);
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_terminate(&self, wv: &WKWebView) {
            if let Some(i) = self.inner_for(sel!(webViewWebContentProcessDidTerminate:)) {
                let _: () = unsafe { msg_send![i, webViewWebContentProcessDidTerminate: wv] };
            }
            if let Some(b) = self.backend() {
                b.fail_pending();
                b.shared.on_backend_event(BackendEvent::Crashed);
            }
        }
    }

    unsafe impl WKUIDelegate for Proxy {
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, _wv: &WKWebView, message: &NSString, _frame: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            self.dialog(Dialog::Alert(done.copy()), "alert", message, String::new());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, _wv: &WKWebView, message: &NSString, _frame: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            self.dialog(Dialog::Confirm(done.copy()), "confirm", message, String::new());
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            _wv: &WKWebView,
            message: &NSString,
            default: *mut NSString,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let default = unsafe { default.as_ref() }.map(|d| d.to_string()).unwrap_or_default();
            self.dialog(Dialog::Prompt(done.copy(), default.clone()), "prompt", message, default);
        }

        #[unsafe(method(webViewDidClose:))]
        fn did_close(&self, wv: &WKWebView) {
            if let Some(i) = self.inner_for(sel!(webViewDidClose:)) {
                let _: () = unsafe { msg_send![i, webViewDidClose: wv] };
            }
            if let Some(b) = self.backend() {
                b.shared.on_backend_event(BackendEvent::Closed);
            }
        }
    }
);

impl Proxy {
    fn new(mtm: MainThreadMarker, inner: Option<Retained<AnyObject>>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ProxyIvars { inner, backend: RefCell::new(Weak::new()) });
        unsafe { msg_send![super(this), init] }
    }

    fn backend(&self) -> Option<Rc<Mac>> {
        self.ivars().backend.borrow().upgrade()
    }

    fn inner_for(&self, sel: Sel) -> Option<&AnyObject> {
        let inner = self.ivars().inner.as_deref()?;
        let yes: bool = unsafe { msg_send![inner, respondsToSelector: sel] };
        yes.then_some(inner)
    }

    fn dialog(&self, d: Dialog, kind: &'static str, message: &NSString, default_value: String) {
        let Some(b) = self.backend() else {
            d.answer(false, None);
            return;
        };
        if let Some(old) = b.dialog.borrow_mut().replace(d) {
            old.answer(false, None);
        }
        b.shared.on_backend_event(BackendEvent::Dialog { kind, message: message.to_string(), default_value });
    }
}

fn url_of(wv: &WKWebView) -> String {
    unsafe { wv.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_else(|| "about:blank".into())
}

fn failing_url(error: &NSError) -> Option<String> {
    let info = error.userInfo();
    let v = info.objectForKey(&NSString::from_str("NSErrorFailingURLStringKey"))?;
    v.downcast::<NSString>().ok().map(|s| s.to_string())
}

/// A navigation cancelled by a newer one (NSURLErrorCancelled) or interrupted by a policy decision
/// (WebKitErrorFrameLoadInterruptedByPolicyChange) is not a failure.
fn cancelled(error: &NSError) -> bool {
    let domain = error.domain().to_string();
    (domain == "NSURLErrorDomain" && error.code() == -999) || (domain == "WebKitErrorDomain" && error.code() == 102)
}

#[cfg(feature = "wry")]
impl crate::Attachable for wry::WebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, Error> {
        use wry::WebViewExtMacOS;
        let wv = self.webview();
        attach(core, &wv)
    }
}

impl crate::Attachable for WKWebView {
    fn __attach(&self, core: &Arc<Core>) -> Result<u64, Error> {
        attach(core, self)
    }
}

/// Attaches to a WKWebView. Must run on the main thread.
pub fn attach(core: &Arc<Core>, webview: &WKWebView) -> Result<u64, Error> {
    let mtm = MainThreadMarker::new().ok_or(Error::Unsupported("attach must run on the main thread"))?;
    let bridge = Bridge::install(webview, BridgeOptions { name: "pwwv", payload: INJECTED });
    let ucc = unsafe { webview.configuration().userContentController() };
    let hooks = super::PAGE_HOOKS.replace("__POST__", "globalThis.webkit&&webkit.messageHandlers&&webkit.messageHandlers.pwwvpage");
    unsafe { ucc.addUserScript(&user_script(mtm, &hooks)) };

    let nav = Proxy::new(mtm, unsafe { webview.navigationDelegate() }.map(Retained::<AnyObject>::from));
    let uid = Proxy::new(mtm, unsafe { webview.UIDelegate() }.map(Retained::<AnyObject>::from));
    unsafe {
        webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*nav)));
        webview.setUIDelegate(Some(ProtocolObject::from_ref(&*uid)));
    }

    let ui = ui::Ui::new(|f| dispatch2::DispatchQueue::main().exec_async(f));
    let size = webview.frame().size;
    let loading = unsafe { webview.isLoading() };
    let initial = PageState {
        url: url_of(webview),
        dcl: !loading,
        load: !loading,
        viewport: ((size.width as i32).max(1), (size.height as i32).max(1)),
        ..Default::default()
    };
    let version = webkit_version();
    let wv = webview.retain();
    core.add_page(ui, "webkit", version, initial, move |shared| {
        let close_observer = wv.window().map(|w| {
            let s = shared.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| s.on_backend_event(BackendEvent::Closed));
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(&NSString::from_str("NSWindowWillCloseNotification")),
                    Some(&w),
                    None,
                    &block,
                )
            }
        });
        let b = Rc::new_cyclic(|me| Mac {
            me: me.clone(),
            bridge: bridge.clone(),
            webview: wv.clone(),
            shared: shared.clone(),
            mtm,
            dialog: RefCell::new(None),
            init_scripts: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            buttons: Cell::new(0),
            focused: Cell::new(false),
            event_number: Cell::new(1),
            _proxies: [nav.clone(), uid.clone()],
            _close_observer: close_observer,
        });
        *nav.ivars().backend.borrow_mut() = Rc::downgrade(&b);
        *uid.ivars().backend.borrow_mut() = Rc::downgrade(&b);
        let s = shared.clone();
        bridge.add_handler(World::Main, "pwwvpage", move |text| {
            if text.contains(r#""e":"dcl""#) {
                s.on_backend_event(BackendEvent::DomContentLoaded);
            } else {
                s.on_backend_event(BackendEvent::Page(text.to_string()));
            }
        });
        ui::set_backend(b);
    })
}

/// WebKit updates `:hover` and hit-tests mouse moves only while its window is the key window, and a
/// window is key only while its app is active. An app tested in the background (a CI runner, or behind
/// the developer's terminal) never is, so mouse moves would only reach scrollbars. Give this one window
/// a subclass that reports key and ask WebKit to read it again. The app is not activated, so it does
/// not take focus from anything.
fn report_key(window: &objc2_app_kit::NSWindow) {
    unsafe extern "C" {
        fn object_setClass(obj: *mut AnyObject, cls: *const AnyClass) -> *const AnyClass;
    }
    extern "C-unwind" fn is_key(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    let obj: &AnyObject = window.as_ref();
    let base = obj.class();
    if base.name().to_bytes().starts_with(b"PWWVKeyWindow_") {
        return;
    }
    let Ok(name) = std::ffi::CString::new(format!("PWWVKeyWindow_{}", base.name().to_string_lossy())) else { return };
    let cls = AnyClass::get(&name).or_else(|| {
        let mut b = ClassBuilder::new(&name, base)?;
        unsafe { b.add_method(sel!(isKeyWindow), is_key as extern "C-unwind" fn(_, _) -> _) };
        Some(b.register())
    });
    let Some(cls) = cls else { return };
    unsafe {
        object_setClass(obj as *const AnyObject as *mut AnyObject, cls);
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(&NSString::from_str("NSWindowDidBecomeKeyNotification"), Some(obj));
    }
}

fn user_script(mtm: MainThreadMarker, source: &str) -> Retained<WKUserScript> {
    unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            WKUserScript::alloc(mtm),
            &NSString::from_str(source),
            WKUserScriptInjectionTime::AtDocumentStart,
            true,
        )
    }
}

fn webkit_version() -> String {
    let bundle = NSBundle::bundleWithIdentifier(&NSString::from_str("com.apple.WebKit"));
    bundle
        .and_then(|b| b.objectForInfoDictionaryKey(&NSString::from_str("CFBundleShortVersionString")))
        .and_then(|v| v.downcast::<NSString>().ok())
        .map(|v| v.to_string())
        .unwrap_or_else(|| "0".into())
}

fn bridge_err(e: BridgeError) -> String {
    match e {
        BridgeError::Navigated => "Execution context was destroyed, most likely because of a navigation".into(),
        BridgeError::Script(m) | BridgeError::Webview(m) => m,
    }
}

impl Mac {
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

    fn snapshot(&self, rect: Option<CGRect>, reply: Reply<Vec<u8>>, after: Option<Box<dyn FnOnce()>>) {
        let cfg = unsafe { WKSnapshotConfiguration::new(self.mtm) };
        if let Some(r) = rect {
            unsafe { cfg.setRect(r) };
        }
        let slot = Cell::new(Some((reply, after)));
        let block = RcBlock::new(move |img: *mut NSImage, err: *mut NSError| {
            let Some((reply, after)) = slot.take() else { return };
            if let Some(f) = after {
                f();
            }
            reply(match (unsafe { img.as_ref() }, unsafe { err.as_ref() }) {
                (Some(img), _) => png(img),
                (None, Some(e)) => Err(e.localizedDescription().to_string()),
                (None, None) => Err("the snapshot returned no image".into()),
            });
        });
        unsafe { self.webview.takeSnapshotWithConfiguration_completionHandler(Some(&cfg), &block) };
    }

    /// Converts a point in CSS pixels (top-left origin) to the webview's window coordinates.
    fn window_point(&self, x: f64, y: f64) -> CGPoint {
        let h = self.webview.frame().size.height;
        let p = CGPoint::new(x, if self.webview.isFlipped() { y } else { h - y });
        self.webview.convertPoint_toView(p, None)
    }

    fn window_number(&self) -> isize {
        self.webview.window().map_or(0, |w| w.windowNumber())
    }

    fn next_event_number(&self) -> isize {
        let n = self.event_number.get();
        self.event_number.set(n + 1);
        n
    }

    fn focus(&self) {
        if self.focused.replace(true) {
            return;
        }
        if let Some(w) = self.webview.window() {
            w.makeFirstResponder(Some(&self.webview));
            w.makeKeyWindow();
            if !w.isKeyWindow() {
                report_key(&w);
            }
        }
    }

    fn mouse(&self, ty: NSEventType, x: f64, y: f64, clicks: u32, mods: u32) {
        let pressure =
            if matches!(ty, NSEventType::LeftMouseUp | NSEventType::RightMouseUp | NSEventType::OtherMouseUp) { 0.0 } else { 1.0 };
        let Some(ev) = ({
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                ty,
                self.window_point(x, y),
                flags(mods),
                uptime(),
                self.window_number(),
                None,
                self.next_event_number(),
                clicks as isize,
                pressure,
            )
        }) else {
            return;
        };
        let wv = &self.webview;
        match ty {
            NSEventType::LeftMouseDown => wv.mouseDown(&ev),
            NSEventType::LeftMouseUp => wv.mouseUp(&ev),
            NSEventType::RightMouseDown => wv.rightMouseDown(&ev),
            NSEventType::RightMouseUp => wv.rightMouseUp(&ev),
            NSEventType::OtherMouseDown => wv.otherMouseDown(&ev),
            NSEventType::OtherMouseUp => wv.otherMouseUp(&ev),
            NSEventType::LeftMouseDragged => wv.mouseDragged(&ev),
            NSEventType::RightMouseDragged => wv.rightMouseDragged(&ev),
            NSEventType::OtherMouseDragged => wv.otherMouseDragged(&ev),
            _ => wv.mouseMoved(&ev),
        }
    }

    fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) {
        let Some(window) = self.webview.window() else { return };
        // CG events use global coordinates with a top-left origin on the main screen.
        let p = window.convertPointToScreen(self.window_point(x, y));
        let screen_h = NSScreen::screens(self.mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
        let ev = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, -dy.round() as i32, -dx.round() as i32, 0);
        let Some(ev) = ev else { return };
        {
            CGEvent::set_location(Some(&ev), CGPoint::new(p.x, screen_h - p.y));
            let n = window.windowNumber() as i64;
            CGEvent::set_integer_value_field(Some(&ev), CGEventField::MouseEventWindowUnderMousePointer, n);
            CGEvent::set_integer_value_field(Some(&ev), CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent, n);
        }
        if let Some(ns) = NSEvent::eventWithCGEvent(&ev) {
            self.webview.scrollWheel(&ns);
        }
    }

    fn key(&self, k: &KeyDef, mods: u32, down: bool) {
        let (code, chars, base) = mac_key(k);
        let ty = if k.modifier != 0 {
            NSEventType::FlagsChanged
        } else if down {
            NSEventType::KeyDown
        } else {
            NSEventType::KeyUp
        };
        let Some(ev) = ({
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                ty,
                CGPoint::ZERO,
                flags(mods),
                uptime(),
                self.window_number(),
                None,
                &NSString::from_str(if k.modifier != 0 { "" } else { &chars }),
                &NSString::from_str(if k.modifier != 0 { "" } else { &base }),
                false,
                code,
            )
        }) else {
            return;
        };
        let wv = &self.webview;
        match ty {
            NSEventType::FlagsChanged => wv.flagsChanged(&ev),
            NSEventType::KeyDown => {
                // Command shortcuts arrive as key equivalents before keyDown in normal dispatch.
                if mods & modifiers::META == 0 || !wv.performKeyEquivalent(&ev) {
                    wv.keyDown(&ev)
                }
            }
            _ => wv.keyUp(&ev),
        }
    }
}

fn uptime() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

fn flags(m: u32) -> NSEventModifierFlags {
    let mut f = NSEventModifierFlags::empty();
    if m & modifiers::SHIFT != 0 {
        f |= NSEventModifierFlags::Shift;
    }
    if m & modifiers::CONTROL != 0 {
        f |= NSEventModifierFlags::Control;
    }
    if m & modifiers::ALT != 0 {
        f |= NSEventModifierFlags::Option;
    }
    if m & modifiers::META != 0 {
        f |= NSEventModifierFlags::Command;
    }
    f
}

fn png(img: &NSImage) -> Result<Vec<u8>, String> {
    let tiff = img.TIFFRepresentation().ok_or("the snapshot has no bitmap")?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("the snapshot bitmap could not be read")?;
    let data =
        unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.ok_or("PNG encoding failed")?;
    Ok(data.to_vec())
}

/// Mac virtual key code, `characters` and `charactersIgnoringModifiers` for a key (US layout).
fn mac_key(k: &KeyDef) -> (u16, String, String) {
    let f = |c: u32| char::from_u32(c).map(String::from).unwrap_or_default();
    let named = |code: u16, ch: &str| (code, ch.to_string(), ch.to_string());
    match k.key.as_str() {
        "Enter" => named(0x24, "\r"),
        "Tab" => named(0x30, "\t"),
        "Backspace" => named(0x33, "\u{7f}"),
        "Escape" => named(0x35, "\u{1b}"),
        "Delete" => (0x75, f(0xF728), f(0xF728)),
        "Insert" => (0x72, f(0xF727), f(0xF727)),
        "Home" => (0x73, f(0xF729), f(0xF729)),
        "End" => (0x77, f(0xF72B), f(0xF72B)),
        "PageUp" => (0x74, f(0xF72C), f(0xF72C)),
        "PageDown" => (0x79, f(0xF72D), f(0xF72D)),
        "ArrowUp" => (0x7E, f(0xF700), f(0xF700)),
        "ArrowDown" => (0x7D, f(0xF701), f(0xF701)),
        "ArrowLeft" => (0x7B, f(0xF702), f(0xF702)),
        "ArrowRight" => (0x7C, f(0xF703), f(0xF703)),
        " " => named(0x31, " "),
        "Shift" => named(0x38, ""),
        "Control" => named(0x3B, ""),
        "Alt" => named(0x3A, ""),
        "Meta" => named(0x37, ""),
        "CapsLock" => named(0x39, ""),
        key => {
            if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=20).contains(n)) {
                const FN: [u16; 20] = [
                    0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
                ];
                let ch = f(0xF703 + n);
                return (FN[n as usize - 1], ch.clone(), ch);
            }
            let text = k.text.clone().unwrap_or_else(|| key.to_string());
            let mut cs = key.chars();
            let code = match (cs.next(), cs.next()) {
                (Some(c), None) => ansi_code(c.to_ascii_lowercase()),
                _ => 0xFFFF,
            };
            let base = unshifted(key.chars().next().unwrap_or(' ')).to_string();
            (if code == 0xFFFF { 0 } else { code }, text, base)
        }
    }
}

fn unshifted(c: char) -> char {
    const PAIRS: &str = "!1@2#3$4%5^6&7*8(9)0_-+={[}]|\\:;\"'<,>.?/~`";
    let b: Vec<char> = PAIRS.chars().collect();
    b.chunks(2).find(|p| p[0] == c).map_or(c.to_ascii_lowercase(), |p| p[1])
}

fn ansi_code(c: char) -> u16 {
    const ROWS: &[(char, u16)] = &[
        ('a', 0x00),
        ('s', 0x01),
        ('d', 0x02),
        ('f', 0x03),
        ('h', 0x04),
        ('g', 0x05),
        ('z', 0x06),
        ('x', 0x07),
        ('c', 0x08),
        ('v', 0x09),
        ('b', 0x0B),
        ('q', 0x0C),
        ('w', 0x0D),
        ('e', 0x0E),
        ('r', 0x0F),
        ('y', 0x10),
        ('t', 0x11),
        ('1', 0x12),
        ('2', 0x13),
        ('3', 0x14),
        ('4', 0x15),
        ('6', 0x16),
        ('5', 0x17),
        ('=', 0x18),
        ('9', 0x19),
        ('7', 0x1A),
        ('-', 0x1B),
        ('8', 0x1C),
        ('0', 0x1D),
        (']', 0x1E),
        ('o', 0x1F),
        ('u', 0x20),
        ('[', 0x21),
        ('i', 0x22),
        ('p', 0x23),
        ('l', 0x25),
        ('j', 0x26),
        ('\'', 0x27),
        ('k', 0x28),
        (';', 0x29),
        ('\\', 0x2A),
        (',', 0x2B),
        ('/', 0x2C),
        ('n', 0x2D),
        ('m', 0x2E),
        ('.', 0x2F),
        ('`', 0x32),
    ];
    let c = unshifted(c);
    ROWS.iter().find(|(k, _)| *k == c).map_or(0xFFFF, |(_, v)| *v)
}

fn button_bit(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
    }
}

impl Backend for Mac {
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
        if let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) {
            unsafe { self.webview.loadRequest(&NSURLRequest::requestWithURL(&u)) };
        } else {
            self.shared.on_backend_event(BackendEvent::NavigationFailed { url: url.into(), error: "invalid URL".into() });
        }
    }

    fn reload(&self) {
        unsafe { self.webview.reload() };
    }

    fn history(&self, delta: i32) -> bool {
        unsafe {
            match delta {
                -1 if self.webview.canGoBack() => self.webview.goBack().is_some(),
                1 if self.webview.canGoForward() => self.webview.goForward().is_some(),
                _ => false,
            }
        }
    }

    fn screenshot(&self, full_page: bool, clip: Option<[f64; 4]>, reply: Reply<Vec<u8>>) {
        let rect = clip.map(|[x, y, w, h]| CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
        if !full_page {
            self.snapshot(rect, reply, None);
            return;
        }
        // WKWebView renders only what is on screen: grow the view to the document, snapshot, restore.
        let this = self.me.clone();
        let size_js = "return JSON.stringify([document.documentElement.scrollWidth,document.documentElement.scrollHeight])".to_string();
        self.bridge.run_async(World::Main, size_js, move |r| {
            let Some(this) = this.upgrade() else { return reply(Err("the page closed".into())) };
            let (w, h) = r.ok().and_then(|s| serde_json::from_str::<(f64, f64)>(&s).ok()).unwrap_or((0.0, 0.0));
            let old = this.webview.frame();
            let size = CGSize::new(w.max(old.size.width), h.max(old.size.height));
            this.webview.setFrameSize(size);
            let wv = this.webview.clone();
            this.snapshot(Some(CGRect::new(CGPoint::ZERO, size)), reply, Some(Box::new(move || wv.setFrame(old))));
        });
    }

    fn input(&self, ev: InputEvent) {
        self.focus();
        match ev {
            InputEvent::MouseMove { x, y, modifiers } => {
                let b = self.buttons.get();
                let ty = if b & 1 != 0 {
                    NSEventType::LeftMouseDragged
                } else if b & 2 != 0 {
                    NSEventType::RightMouseDragged
                } else if b & 4 != 0 {
                    NSEventType::OtherMouseDragged
                } else {
                    NSEventType::MouseMoved
                };
                self.mouse(ty, x, y, 0, modifiers);
            }
            InputEvent::MouseDown { x, y, button, click_count, modifiers } => {
                self.buttons.set(self.buttons.get() | button_bit(button));
                let ty = match button {
                    MouseButton::Left => NSEventType::LeftMouseDown,
                    MouseButton::Right => NSEventType::RightMouseDown,
                    MouseButton::Middle => NSEventType::OtherMouseDown,
                };
                self.mouse(ty, x, y, click_count, modifiers);
            }
            InputEvent::MouseUp { x, y, button, click_count, modifiers } => {
                self.buttons.set(self.buttons.get() & !button_bit(button));
                let ty = match button {
                    MouseButton::Left => NSEventType::LeftMouseUp,
                    MouseButton::Right => NSEventType::RightMouseUp,
                    MouseButton::Middle => NSEventType::OtherMouseUp,
                };
                self.mouse(ty, x, y, click_count, modifiers);
            }
            InputEvent::Wheel { x, y, dx, dy, .. } => self.wheel(x, y, dx, dy),
            InputEvent::KeyDown { key, modifiers } => self.key(&key, modifiers, true),
            InputEvent::KeyUp { key, modifiers } => self.key(&key, modifiers, false),
        }
    }

    fn viewport(&self) -> (i32, i32) {
        let s = self.webview.frame().size;
        (s.width as i32, s.height as i32)
    }

    fn is_loading(&self) -> bool {
        unsafe { self.webview.isLoading() }
    }

    fn set_viewport(&self, width: i32, height: i32) {
        let (cw, ch) = self.viewport();
        if let Some(w) = self.webview.window()
            && let Some(content) = w.contentView()
        {
            let s = content.frame().size;
            w.setContentSize(CGSize::new((s.width + (width - cw) as f64).max(1.0), (s.height + (height - ch) as f64).max(1.0)));
        }
        self.webview.setFrameSize(CGSize::new(width as f64, height as f64));
    }

    fn add_init_script(&self, id: u64, source: &str) {
        let script = user_script(self.mtm, source);
        unsafe { self.webview.configuration().userContentController().addUserScript(&script) };
        self.init_scripts.borrow_mut().push((id, script));
    }

    fn remove_init_script(&self, id: u64) {
        let mut scripts = self.init_scripts.borrow_mut();
        let Some(i) = scripts.iter().position(|(x, _)| *x == id) else { return };
        let (_, gone) = scripts.remove(i);
        // WebKit can only remove all user scripts; add back every other one, the app's included.
        unsafe {
            let ucc = self.webview.configuration().userContentController();
            let all = ucc.userScripts();
            ucc.removeAllUserScripts();
            for s in all.iter() {
                if !std::ptr::eq(&*s, &*gone) {
                    ucc.addUserScript(&s);
                }
            }
        }
    }

    fn answer_dialog(&self, accept: bool, prompt_text: Option<String>) {
        if let Some(d) = self.dialog.borrow_mut().take() {
            d.answer(accept, prompt_text);
        }
    }

    fn close(&self) {
        if let Some(w) = self.webview.window() {
            w.performClose(None);
        }
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        // WebKit raises an exception if a dialog's completion handler is never called.
        if let Some(d) = self.dialog.get_mut().take() {
            d.answer(false, None);
        }
    }
}
