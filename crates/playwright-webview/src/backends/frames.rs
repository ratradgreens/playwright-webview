//! Child frames for backends whose script API reaches only the top frame (WebKitGTK, Android WebView).
//! The frame agent (`frames.js`) runs in the bridge's isolated world of every frame and its main-world
//! half (`frames_main.js`) in every frame's main world. Calls go down from the top frame by postMessage;
//! results, new documents and detaches come back as messages through a host channel (a WebKit script
//! message handler, or a DevTools binding), handed to [`Frames::on_message`].

use crate::agent::Shared;
use crate::agent::ui::{BackendEvent, Reply};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const AGENT: &str = include_str!("frames.js");
const MAIN: &str = include_str!("frames_main.js");

/// Function body run in the top frame's isolated world with the string variable `m` set to the operation
/// (JSON). Returns "ok" once the operation is on its way.
pub(super) const ROUTE: &str = "const f=globalThis.__pwwvFrame;if(!f||!f.route)return 'none';f.route(JSON.parse(m));return 'ok';";

const NAVIGATED: &str = "Execution context was destroyed, most likely because of a navigation";

/// The frame agent and its main-world half for one webview, sharing a fresh token. `boot` is the code a
/// child frame runs before its first call (the bridge shim and the in-page script).
pub(super) fn scripts(boot: &str) -> (String, String) {
    let token = Value::String(random_token()).to_string();
    (AGENT.replace("__TOKEN__", &token).replace("__BOOT__", boot), MAIN.replace("__TOKEN__", &token))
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

/// Call id -> (frame key, reply).
type Pending = Rc<RefCell<HashMap<u64, (String, Reply<String>)>>>;

/// Child-frame calls waiting for their result message. Cheap to clone; clones share state.
#[derive(Clone, Default)]
pub(super) struct Frames {
    pending: Pending,
    seq: Rc<Cell<u64>>,
}

impl Frames {
    /// Registers a call to frame `to`. Returns the operation to pass to [`ROUTE`] as `m`, and the
    /// callback for ROUTE's own result (it fails the call when the operation could not be sent).
    pub fn start(&self, to: &str, mut op: Value, reply: Reply<String>) -> (String, impl FnOnce(Result<String, String>) + 'static) {
        let cid = self.seq.get() + 1;
        self.seq.set(cid);
        op["t"] = "call".into();
        op["to"] = to.into();
        op["cid"] = cid.into();
        self.pending.borrow_mut().insert(cid, (to.to_string(), reply));
        let pending = self.pending.clone();
        let sent = move |r: Result<String, String>| {
            let err = match r {
                Ok(s) if s == "ok" => return,
                Ok(_) => "the frame agent is not installed in this document".to_string(),
                Err(e) => e,
            };
            let entry = pending.borrow_mut().remove(&cid);
            if let Some((_, reply)) = entry {
                reply(Err(err));
            }
        };
        (op.to_string(), sent)
    }

    /// Fails the calls whose frame key matches (their document is gone).
    pub fn fail(&self, gone: impl Fn(&str) -> bool) {
        let ids: Vec<u64> = self.pending.borrow().iter().filter(|(_, (k, _))| gone(k)).map(|(id, _)| *id).collect();
        for id in ids {
            let entry = self.pending.borrow_mut().remove(&id);
            if let Some((_, reply)) = entry {
                reply(Err(NAVIGATED.into()));
            }
        }
    }

    /// Handles one message from the frame agent: a call's result, a frame's new document or load
    /// state, or a detached frame.
    pub fn on_message(&self, text: &str, shared: &Shared) {
        if crate::agent::conn::debug() {
            eprintln!("[pwwv] frame message {}", text.chars().take(300).collect::<String>());
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match v["t"].as_str() {
            Some("result") => {
                let Some(cid) = v["cid"].as_u64() else { return };
                let entry = self.pending.borrow_mut().remove(&cid);
                let Some((_, reply)) = entry else { return };
                if v["gone"].as_u64().is_some() {
                    reply(Err(NAVIGATED.into()));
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
                    self.fail(|k| k == key || k.starts_with(&prefix));
                }
                shared.on_backend_event(BackendEvent::Frame {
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
                self.fail(|k| k == key || k.starts_with(&prefix));
                shared.on_backend_event(BackendEvent::FrameDetached { key });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frame_scripts_have_each_placeholder_once() {
        // A placeholder in a comment would be replaced too and break the script.
        assert_eq!(super::AGENT.matches("__TOKEN__").count(), 1);
        assert_eq!(super::AGENT.matches("__BOOT__").count(), 1);
        assert_eq!(super::MAIN.matches("__TOKEN__").count(), 1);
        let (agent, main) = super::scripts("BOOT();");
        assert!(agent.contains("BOOT();") && !agent.contains("__TOKEN__") && !main.contains("__TOKEN__"));
    }
}
