//! WebView2 implementation (Windows), over the Chrome DevTools Protocol that WebView2 exposes through
//! `CallDevToolsProtocolMethod`.
//!
//! - Calls run in an isolated world made with `Page.createIsolatedWorld`, one per document, created
//!   on first use; the shim and payload are evaluated in it right away.
//! - Page-to-host events go through a CDP binding (`Runtime.addBinding`) exposed only to that world.
//!   `chrome.webview.postMessage` is the app's own channel (wry's IPC), so the bridge stays off it.
//! - While an `Input.*` command is in flight, later commands wait. Input travels through the browser
//!   process and scripts do not, so without the wait a script could run before the page saw the
//!   event. CDP answers an input command once the page has handled the event.

use crate::{BridgeError, BridgeOptions, World, shim_source};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2DevToolsProtocolEventReceiver};
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler, take_pwstr};
use windows::core::{HSTRING, PWSTR};

type EventHandler = Box<dyn Fn(&str)>;
type Cb = Box<dyn FnOnce(Result<Value, BridgeError>)>;
type CtxCb = Box<dyn FnOnce(Result<i64, BridgeError>)>;

/// Name of the binding the shim posts events through.
const BINDING: &str = "__pwwvPost";

/// Function for `call`: `m` is the method, `a` the JSON arguments.
const CALL_FN: &str = "async function(m,a){const b=globalThis.__pwwvBridge;if(!b)return \"\\u0001pwwv:missing\";\
const r=await b.call(m,JSON.parse(a));return r===undefined?\"null\":JSON.stringify(r);}";

/// A bridge installed on one WebView2. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct Bridge {
    inner: Rc<Inner>,
}

struct Inner {
    webview: ICoreWebView2,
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
    queue: RefCell<VecDeque<(String, String, Cb)>>,
    receivers: RefCell<Vec<ICoreWebView2DevToolsProtocolEventReceiver>>,
}

impl Bridge {
    /// Installs the bridge on `webview`. Must run on the UI thread. Nothing is injected into the page
    /// until the first call.
    pub fn install(webview: &ICoreWebView2, opts: BridgeOptions) -> Result<Bridge, BridgeError> {
        let bootstrap = format!("{}\n{}", shim_source(opts.name), opts.payload);
        let name = opts.name;
        let b = Bridge {
            inner: Rc::new(Inner {
                webview: webview.clone(),
                opts,
                bootstrap,
                on_event: RefCell::new(None),
                context: Cell::new(None),
                generation: Cell::new(0),
                waiting: RefCell::new(None),
                frame_id: RefCell::new(None),
                barrier: Cell::new(false),
                queue: RefCell::new(VecDeque::new()),
                receivers: RefCell::new(Vec::new()),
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
        unsafe {
            let receiver = self.inner.webview.GetDevToolsProtocolEventReceiver(&HSTRING::from(event)).map_err(werr)?;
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
            self.inner.receivers.borrow_mut().push(receiver);
        }
        Ok(())
    }

    /// The webview this bridge is installed on.
    pub fn webview(&self) -> &ICoreWebView2 {
        &self.inner.webview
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

fn send(inner: &Rc<Inner>, method: &str, params: &str, reply: Cb) {
    let barrier = method.starts_with("Input.");
    if barrier {
        inner.barrier.set(true);
    }
    let slot = Rc::new(RefCell::new(Some(reply)));
    let s = slot.clone();
    let weak = Rc::downgrade(inner);
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
        let r = parse_reply(hr, json);
        if barrier && let Some(inner) = weak.upgrade() {
            release(&inner);
        }
        if let Some(reply) = s.borrow_mut().take() {
            reply(r);
        }
        Ok(())
    }));
    let sent = unsafe { inner.webview.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) };
    if let Err(e) = sent {
        if barrier {
            release(inner);
        }
        if let Some(reply) = slot.borrow_mut().take() {
            reply(Err(werr(e)));
        }
    }
}

fn release(inner: &Rc<Inner>) {
    inner.barrier.set(false);
    while !inner.barrier.get() {
        let Some((m, p, cb)) = inner.queue.borrow_mut().pop_front() else { break };
        send(inner, &m, &p, cb);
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

fn is_navigation(msg: &str) -> bool {
    msg.contains("Cannot find context") || msg.contains("context was destroyed") || msg.contains("navigated or closed")
}

fn werr(e: windows::core::Error) -> BridgeError {
    let msg = e.message().to_string();
    if cut_by_navigation(&e, &msg) { BridgeError::Navigated } else { BridgeError::Webview(with_code(msg, &e)) }
}
