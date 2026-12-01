//! Android WebView implementation: the DevTools Protocol bridge in [`crate::cdp`], over the WebView's
//! own DevTools socket (`@webview_devtools_remote_<pid>`, open while
//! `WebView.setWebContentsDebuggingEnabled(true)`).
//!
//! The bridge does not own the connection. The caller writes each outgoing message (`write`) and hands
//! every incoming one to [`Socket::dispatch`] on the UI thread.

use crate::cdp::{Done, Transport, is_navigation};
use crate::{BridgeError, BridgeOptions};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// A bridge installed on one Android WebView. Cheap to clone; all clones share state.
pub type Bridge = crate::cdp::Bridge<Socket>;

type Writer = Box<dyn FnMut(String) -> std::io::Result<()>>;
type Handler = Rc<dyn Fn(&str)>;

/// DevTools access through a WebSocket the caller owns.
pub struct Socket {
    write: RefCell<Writer>,
    next_id: Cell<u64>,
    pending: RefCell<HashMap<u64, Done>>,
    subscribers: RefCell<HashMap<String, Vec<Handler>>>,
}

impl crate::cdp::Bridge<Socket> {
    /// Installs the bridge. `write` sends one text message to the DevTools WebSocket.
    pub fn install(write: impl FnMut(String) -> std::io::Result<()> + 'static, opts: BridgeOptions) -> Result<Bridge, BridgeError> {
        let socket = Socket {
            write: RefCell::new(Box::new(write)),
            next_id: Cell::new(1),
            pending: RefCell::new(HashMap::new()),
            subscribers: RefCell::new(HashMap::new()),
        };
        Self::with_transport(socket, opts)
    }
}

impl Socket {
    /// Handles one message from the DevTools WebSocket: a reply or an event.
    pub fn dispatch(&self, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        if let Some(id) = v["id"].as_u64() {
            let Some(done) = self.pending.borrow_mut().remove(&id) else { return };
            if let Some(e) = v.get("error") {
                let msg = e["message"].as_str().unwrap_or("DevTools error").to_string();
                let data = e["data"].as_str().map(|d| format!(" ({d})")).unwrap_or_default();
                return done(Err(if is_navigation(&msg) { BridgeError::Navigated } else { BridgeError::Webview(msg + &data) }));
            }
            return done(Ok(v.get("result").cloned().unwrap_or_else(|| json!({}))));
        }
        let Some(method) = v["method"].as_str() else { return };
        let handlers = self.subscribers.borrow().get(method).cloned().unwrap_or_default();
        if handlers.is_empty() {
            return;
        }
        let params = v.get("params").map(Value::to_string).unwrap_or_else(|| "{}".into());
        for h in handlers {
            h(&params);
        }
    }

    /// Fails every command still waiting for a reply (the connection closed).
    pub fn fail_all(&self, why: &str) {
        let pending: Vec<Done> = self.pending.borrow_mut().drain().map(|(_, d)| d).collect();
        for done in pending {
            done(Err(BridgeError::Webview(why.to_string())));
        }
    }
}

impl Transport for Socket {
    fn send(&self, method: &str, params: &str, done: Done) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let params: Value = serde_json::from_str(params).unwrap_or_else(|_| json!({}));
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.pending.borrow_mut().insert(id, done);
        let sent = (self.write.borrow_mut())(msg);
        if let Err(e) = sent
            && let Some(done) = self.pending.borrow_mut().remove(&id)
        {
            done(Err(BridgeError::Webview(format!("DevTools socket: {e}"))));
        }
    }

    fn subscribe(&self, event: &str, handler: Box<dyn Fn(&str)>) -> Result<(), BridgeError> {
        self.subscribers.borrow_mut().entry(event.to_string()).or_default().push(Rc::from(handler));
        Ok(())
    }
}
