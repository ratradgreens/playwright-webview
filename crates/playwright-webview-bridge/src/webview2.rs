//! WebView2 implementation (Windows): the DevTools Protocol bridge in [`crate::cdp`], with commands
//! sent through `CallDevToolsProtocolMethod` and events received through
//! `GetDevToolsProtocolEventReceiver`.

use crate::cdp::{Done, Transport, is_navigation};
use crate::{BridgeError, BridgeOptions};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2DevToolsProtocolEventReceiver};
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler, take_pwstr};
use windows::core::{HSTRING, PWSTR};

/// A bridge installed on one WebView2. Cheap to clone; all clones share state.
pub type Bridge = crate::cdp::Bridge<WebView2>;

/// DevTools access through WebView2's COM interface.
pub struct WebView2 {
    webview: ICoreWebView2,
    receivers: RefCell<Vec<ICoreWebView2DevToolsProtocolEventReceiver>>,
}

impl crate::cdp::Bridge<WebView2> {
    /// Installs the bridge on `webview`. Must run on the UI thread. Nothing is injected into the page
    /// until the first call.
    pub fn install(webview: &ICoreWebView2, opts: BridgeOptions) -> Result<Bridge, BridgeError> {
        Self::with_transport(WebView2 { webview: webview.clone(), receivers: RefCell::new(Vec::new()) }, opts)
    }

    /// The webview this bridge is installed on.
    pub fn webview(&self) -> &ICoreWebView2 {
        &self.transport().webview
    }
}

impl Transport for WebView2 {
    fn send(&self, method: &str, params: &str, done: Done) {
        let slot = Rc::new(RefCell::new(Some(done)));
        let s = slot.clone();
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            if let Some(done) = s.borrow_mut().take() {
                done(parse_reply(hr, json));
            }
            Ok(())
        }));
        let sent = unsafe { self.webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) };
        if let Err(e) = sent
            && let Some(done) = slot.borrow_mut().take()
        {
            done(Err(werr(e)));
        }
    }

    fn subscribe(&self, event: &str, handler: Box<dyn Fn(&str)>) -> Result<(), BridgeError> {
        unsafe {
            let receiver = self.webview.GetDevToolsProtocolEventReceiver(&HSTRING::from(event)).map_err(werr)?;
            let mut token = 0i64;
            receiver
                .add_DevToolsProtocolEventReceived(
                    &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let mut p = PWSTR::null();
                            args.ParameterObjectAsJson(&mut p)?;
                            handler(&take_pwstr(p));
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(werr)?;
            self.receivers.borrow_mut().push(receiver);
        }
        Ok(())
    }
}

fn parse_reply(hr: windows::core::Result<()>, json: String) -> Result<Value, BridgeError> {
    let v: Option<Value> = serde_json::from_str(&json).ok();
    match hr {
        Ok(()) => v.ok_or_else(|| BridgeError::Webview(format!("bad DevTools reply: {json}"))),
        Err(e) => {
            let msg = v.as_ref().and_then(|v| v["message"].as_str()).map(str::to_string).unwrap_or_else(|| e.message().to_string());
            Err(if is_navigation(&msg) || cut_by_navigation(&e, &msg) {
                BridgeError::Navigated
            } else {
                BridgeError::Webview(with_code(msg, &e))
            })
        }
    }
}

/// A DevTools call that a navigation cut short fails with REGDB_E_CLASSNOTREG ("Class not registered"): the document
/// it ran in is gone. The text is checked too, as WebView2 may carry it in the reply body under another HRESULT.
fn cut_by_navigation(e: &windows::core::Error, msg: &str) -> bool {
    e.code().0 as u32 == 0x8004_0154 || msg.contains("Class not registered")
}

fn with_code(msg: String, e: &windows::core::Error) -> String {
    format!("{msg} (HRESULT {:#010x})", e.code().0 as u32)
}

fn werr(e: windows::core::Error) -> BridgeError {
    let msg = e.message().to_string();
    if cut_by_navigation(&e, &msg) { BridgeError::Navigated } else { BridgeError::Webview(with_code(msg, &e)) }
}
