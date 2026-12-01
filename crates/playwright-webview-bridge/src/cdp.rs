//! The bridge for Chromium webviews, over the Chrome DevTools Protocol. WebView2 and Android WebView
//! differ only in how commands reach DevTools ([`Transport`]); everything else is here.
//!
//! - Calls run in an isolated world made with `Page.createIsolatedWorld`, one per document, created
//!   on first use; the shim and payload are evaluated in it right away.
//! - Page-to-host events go through a CDP binding (`Runtime.addBinding`) exposed only to that world,
//!   so the app's own channels (wry's IPC, JavaScript interfaces) are left alone.
//! - While an `Input.*` command is in flight, later commands wait. Input travels through the browser
//!   process and scripts do not, so without the wait a script could run before the page saw the
//!   event. CDP answers an input command once the page has handled the event.

use crate::{BridgeError, BridgeOptions, World, shim_source};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// The reply to one DevTools command: its result object, or an error.
pub type Done = Box<dyn FnOnce(Result<Value, BridgeError>)>;
type EventHandler = Box<dyn Fn(&str)>;
type CtxCb = Box<dyn FnOnce(Result<i64, BridgeError>)>;

/// How DevTools commands travel to the webview and events come back. Runs on the UI thread.
pub trait Transport: 'static {
    /// Sends `method` with `params` (a JSON object). `done` is called once, later or right away.
    fn send(&self, method: &str, params: &str, done: Done);
    /// Calls `handler` with the parameters (JSON) of each event named `event`.
    fn subscribe(&self, event: &str, handler: Box<dyn Fn(&str)>) -> Result<(), BridgeError>;
}

/// Name of the binding the shim posts events through.
const BINDING: &str = "__pwwvPost";

/// Function for `call`: `m` is the method, `a` the JSON arguments.
const CALL_FN: &str = "async function(m,a){const b=globalThis.__pwwvBridge;if(!b)return \"\\u0001pwwv:missing\";\
const r=await b.call(m,JSON.parse(a));return r===undefined?\"null\":JSON.stringify(r);}";

/// A bridge installed on one Chromium webview. Cheap to clone; all clones share state.
pub struct Bridge<T: Transport> {
    inner: Rc<Inner<T>>,
}

impl<T: Transport> Clone for Bridge<T> {
    fn clone(&self) -> Self {
        Bridge { inner: self.inner.clone() }
    }
}

struct Inner<T> {
    transport: T,
    opts: BridgeOptions,
    bootstrap: String,
    on_event: RefCell<Option<EventHandler>>,
    /// The isolated world of the current document, once created.
    context: Cell<Option<i64>>,
    /// Bumped for each new document, so a world created for an older one is not cached.
    generation: Cell<u64>,
    /// Callers waiting while the isolated world is being created.
    waiting: RefCell<Option<Vec<CtxCb>>>,
    frame_id: RefCell<Option<String>>,
    /// An input command is in flight; commands sent meanwhile wait in `queue`.
    barrier: Cell<bool>,
    queue: RefCell<VecDeque<(String, String, Done)>>,
}

impl<T: Transport> Bridge<T> {
    /// Installs the bridge over `transport`. Nothing is injected into the page until the first call.
    pub fn with_transport(transport: T, opts: BridgeOptions) -> Result<Self, BridgeError> {
        let bootstrap = format!("{}\n{}", shim_source(opts.name), opts.payload);
        let name = opts.name;
        let b = Bridge {
            inner: Rc::new(Inner {
                transport,
                opts,
                bootstrap,
                on_event: RefCell::new(None),
                context: Cell::new(None),
                generation: Cell::new(0),
                waiting: RefCell::new(None),
                frame_id: RefCell::new(None),
                barrier: Cell::new(false),
                queue: RefCell::new(VecDeque::new()),
            }),
        };
        let weak = Rc::downgrade(&b.inner);
        b.subscribe("Runtime.bindingCalled", move |params| {
            let Some(inner) = weak.upgrade() else { return };
            let Ok(v) = serde_json::from_str::<Value>(params) else { return };
            if v["name"] != BINDING {
                return;
            }
            let Some(payload) = v["payload"].as_str() else { return };
            if let Some(h) = inner.on_event.borrow().as_ref()
                && let Some(parts) = crate::decode_events(payload)
            {
                for p in parts {
                    h(p);
                }
            }
        })?;
        b.cdp("Runtime.enable", "{}", |_| {});
        b.cdp("Runtime.addBinding", &json!({ "name": BINDING, "executionContextName": name }).to_string(), |_| {});
        Ok(b)
    }

    /// The transport commands go through.
    pub fn transport(&self) -> &T {
        &self.inner.transport
    }

    /// Sets the handler for page-to-host events. Each event's raw JSON is passed separately.
    pub fn on_event(&self, handler: impl Fn(&str) + 'static) {
        *self.inner.on_event.borrow_mut() = Some(Box::new(handler));
    }

    /// Tells the bridge a new document replaced the old one, so the next call makes a new world.
    pub fn new_document(&self) {
        self.inner.generation.set(self.inner.generation.get() + 1);
        self.inner.context.set(None);
    }

    /// Calls `method` in the page with JSON arguments. The reply is the JSON the page handler returned.
    pub fn call(&self, method: &str, args_json: &str, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let args = if args_json.is_empty() { "null".to_string() } else { args_json.to_string() };
        let method = method.to_string();
        let this = self.clone();
        self.with_context(move |ctx| {
            let ctx = match ctx {
                Ok(c) => c,
                Err(e) => return reply(Err(e)),
            };
            let params = json!({
                "functionDeclaration": CALL_FN,
                "executionContextId": ctx,
                "arguments": [{ "value": method }, { "value": args }],
                "awaitPromise": true,
                "returnByValue": true,
            });
            let again = this.clone();
            this.cdp("Runtime.callFunctionOn", &params.to_string(), move |r| {
                let r = eval_result(r).and_then(|s| if s == "\u{1}pwwv:missing" { Err(BridgeError::Navigated) } else { Ok(s) });
                if matches!(r, Err(BridgeError::Navigated)) && again.inner.context.get() == Some(ctx) {
                    again.inner.context.set(None);
                }
                reply(r)
            });
        });
    }

    /// Runs an async function body (it may `await` and `return`) in the given world and returns
    /// its result converted to a string.
    pub fn run_async(&self, world: World, body: String, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let expression = format!("(async()=>{{{body}\n}})().then(r=>r===undefined||r===null?null:typeof r==='string'?r:String(r))");
        match world {
            World::Main => {
                let params = json!({ "expression": expression, "awaitPromise": true, "returnByValue": true });
                self.cdp("Runtime.evaluate", &params.to_string(), move |r| reply(eval_result(r)));
            }
            World::Isolated => {
                let this = self.clone();
                self.with_context(move |ctx| match ctx {
                    Err(e) => reply(Err(e)),
                    Ok(ctx) => {
                        let params = json!({ "expression": expression, "contextId": ctx, "awaitPromise": true, "returnByValue": true });
                        this.cdp("Runtime.evaluate", &params.to_string(), move |r| reply(eval_result(r)));
                    }
                });
            }
        }
    }

    /// Like `run_async`, with string arguments that the body reads as variables of the same names.
    pub fn run_async_with_args(
        &self,
        world: World,
        body: &str,
        args: &[(&str, &str)],
        reply: impl FnOnce(Result<String, BridgeError>) + 'static,
    ) {
        let mut s = String::new();
        for (k, v) in args {
            s.push_str(&format!("const {k}={};", Value::String((*v).to_string())));
        }
        s.push_str(body);
        self.run_async(world, s, reply);
    }

    /// Sends a DevTools Protocol command. `params` is a JSON object; the reply is the result object.
    pub fn cdp(&self, method: &str, params: &str, reply: impl FnOnce(Result<Value, BridgeError>) + 'static) {
        if self.inner.barrier.get() {
            self.inner.queue.borrow_mut().push_back((method.to_string(), params.to_string(), Box::new(reply)));
        } else {
            send(&self.inner, method, params, Box::new(reply));
        }
    }

    /// Calls `handler` with the parameters (JSON) of each DevTools Protocol event named `event`.
    pub fn subscribe(&self, event: &str, handler: impl Fn(&str) + 'static) -> Result<(), BridgeError> {
        self.inner.transport.subscribe(event, Box::new(handler))
    }

    fn with_context(&self, f: impl FnOnce(Result<i64, BridgeError>) + 'static) {
        if let Some(c) = self.inner.context.get() {
            return f(Ok(c));
        }
        if let Some(w) = self.inner.waiting.borrow_mut().as_mut() {
            w.push(Box::new(f));
            return;
        }
        *self.inner.waiting.borrow_mut() = Some(vec![Box::new(f)]);
        let generation = self.inner.generation.get();
        let this = self.clone();
        self.main_frame(move |frame| {
            let frame = match frame {
                Ok(f) => f,
                Err(e) => return this.finish_waiting(Err(e)),
            };
            let params = json!({ "frameId": frame, "worldName": this.inner.opts.name });
            let t = this.clone();
            this.cdp("Page.createIsolatedWorld", &params.to_string(), move |r| {
                let ctx = match r
                    .and_then(|v| v["executionContextId"].as_i64().ok_or_else(|| BridgeError::Webview("no executionContextId".into())))
                {
                    Ok(c) => c,
                    Err(e) => {
                        // The frame may have been replaced; look it up again next time.
                        t.inner.frame_id.borrow_mut().take();
                        return t.finish_waiting(Err(e));
                    }
                };
                let params = json!({ "expression": t.inner.bootstrap, "contextId": ctx });
                let t2 = t.clone();
                t.cdp("Runtime.evaluate", &params.to_string(), move |r| {
                    let r = eval_result(r).map(|_| ctx);
                    if r.is_ok() && t2.inner.generation.get() == generation {
                        t2.inner.context.set(Some(ctx));
                    }
                    t2.finish_waiting(r);
                });
            });
        });
    }

    fn finish_waiting(&self, r: Result<i64, BridgeError>) {
        let waiting = self.inner.waiting.borrow_mut().take().unwrap_or_default();
        for f in waiting {
            f(r.clone());
        }
    }

    fn main_frame(&self, f: impl FnOnce(Result<String, BridgeError>) + 'static) {
        if let Some(id) = self.inner.frame_id.borrow().clone() {
            return f(Ok(id));
        }
        let this = self.clone();
        self.cdp("Page.getFrameTree", "{}", move |r| {
            let r = r.and_then(|v| {
                v["frameTree"]["frame"]["id"].as_str().map(str::to_string).ok_or_else(|| BridgeError::Webview("no main frame".into()))
            });
            if let Ok(id) = &r {
                *this.inner.frame_id.borrow_mut() = Some(id.clone());
            }
            f(r)
        });
    }
}

fn send<T: Transport>(inner: &Rc<Inner<T>>, method: &str, params: &str, reply: Done) {
    let barrier = method.starts_with("Input.");
    if barrier {
        inner.barrier.set(true);
    }
    let weak = Rc::downgrade(inner);
    inner.transport.send(
        method,
        params,
        Box::new(move |r| {
            if barrier && let Some(inner) = weak.upgrade() {
                release(&inner);
            }
            reply(r)
        }),
    );
}

fn release<T: Transport>(inner: &Rc<Inner<T>>) {
    inner.barrier.set(false);
    while !inner.barrier.get() {
        let Some((m, p, cb)) = inner.queue.borrow_mut().pop_front() else { break };
        send(inner, &m, &p, cb);
    }
}

/// Converts a `Runtime.evaluate`/`callFunctionOn` reply to the string the page returned.
fn eval_result(r: Result<Value, BridgeError>) -> Result<String, BridgeError> {
    let v = r?;
    if let Some(ex) = v.get("exceptionDetails") {
        let e = &ex["exception"];
        let msg = match (e["description"].as_str(), &e["value"]) {
            // An Error's description is its stack; keep the "Name: message" part.
            (Some(d), _) => d.split("\n    at ").next().unwrap_or(d).to_string(),
            (None, Value::String(s)) => s.clone(),
            (None, Value::Null) => ex["text"].as_str().unwrap_or("script error").to_string(),
            (None, other) => other.to_string(),
        };
        return Err(if is_navigation(&msg) { BridgeError::Navigated } else { BridgeError::Script(msg) });
    }
    Ok(match &v["result"]["value"] {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        other => other.to_string(),
    })
}

/// Whether a DevTools error message means the document went away.
pub fn is_navigation(msg: &str) -> bool {
    msg.contains("Cannot find context") || msg.contains("context was destroyed") || msg.contains("navigated or closed")
}
