//! WebKitGTK implementation: script message handler for events, async JS functions for calls.

use crate::{BridgeError, BridgeOptions, World, shim_source};
use javascriptcore::ValueExt;
use std::cell::RefCell;
use std::rc::Rc;
use webkit2gtk::{UserContentManager, WebView};
use webkit2gtk::{UserContentManagerExt, WebViewExt};

type EventHandler = Box<dyn Fn(&str)>;

/// A bridge installed on one WebKitGTK webview. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct Bridge {
    inner: Rc<Inner>,
}

struct Inner {
    webview: WebView,
    opts: BridgeOptions,
    bootstrap: String,
    on_event: RefCell<Option<EventHandler>>,
}

impl Bridge {
    /// Installs the bridge on `webview`. Must run on the UI thread. Nothing is injected into the page
    /// until the first call.
    pub fn install(webview: &WebView, opts: BridgeOptions) -> Bridge {
        let bootstrap = format!("{}\n{}", shim_source(opts.name), opts.payload);
        let inner = Rc::new(Inner { webview: webview.clone(), opts, bootstrap, on_event: RefCell::new(None) });
        if let Some(ucm) = webview.user_content_manager() {
            register(&ucm, &inner);
        }
        Bridge { inner }
    }

    /// Sets the handler for page-to-host events. Each event's raw JSON is passed separately.
    pub fn on_event(&self, handler: impl Fn(&str) + 'static) {
        *self.inner.on_event.borrow_mut() = Some(Box::new(handler));
    }

    /// Calls `method` in the page with JSON arguments. The reply is the JSON the page handler returned.
    ///
    /// The method and arguments travel in the call's argument dictionary rather than inside the
    /// function source, so the source is the same for every call and the engine compiles it once
    /// instead of parsing a new function, arguments included, on each call.
    pub fn call(&self, method: &str, args_json: &str, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let dict = glib::VariantDict::new(None);
        dict.insert_value("m", &method.to_variant());
        dict.insert_value("a", &(if args_json.is_empty() { "null" } else { args_json }).to_variant());
        let args = dict.end();
        let this = self.clone();
        self.run_with(World::Isolated, CALL_BODY, Some(args.clone()), move |r| match r {
            Ok(s) if s == "\u{1}pwwv:missing" => {
                let again = this.clone();
                this.eval(&this.inner.bootstrap.clone(), World::Isolated, move |r| match r {
                    Ok(_) => again.run_with(World::Isolated, CALL_BODY, Some(args), move |r| {
                        reply(r.and_then(|s| if s == "\u{1}pwwv:missing" { Err(BridgeError::Navigated) } else { Ok(s) }))
                    }),
                    Err(e) => reply(Err(e)),
                });
            }
            other => reply(other),
        });
    }

    /// Runs an async function body (it may `await` and `return`) in the given world and returns
    /// its result converted to a string. Use this for code that is not a registered handler.
    pub fn run_async(&self, world: World, body: String, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        self.run_with(world, &body, None, reply);
    }

    /// Like `run_async`, with string arguments that the body reads as variables of the same names.
    /// Keeping values out of the source lets the engine reuse the compiled function across calls.
    pub fn run_async_with_args(
        &self,
        world: World,
        body: &str,
        args: &[(&str, &str)],
        reply: impl FnOnce(Result<String, BridgeError>) + 'static,
    ) {
        let dict = glib::VariantDict::new(None);
        for (k, v) in args {
            dict.insert_value(k, &v.to_variant());
        }
        self.run_with(world, body, Some(dict.end()), reply);
    }

    fn run_with(&self, world: World, body: &str, args: Option<glib::Variant>, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let world_name = match world {
            World::Main => None,
            World::Isolated => Some(self.inner.opts.name),
        };
        self.inner
            .webview
            .call_async_javascript_function(body, args.as_ref(), world_name, None, None::<&gio::Cancellable>, move |r| reply(convert(r)));
    }

    /// Evaluates a script (not a function body) in the given world. This is the slow fallback.
    pub fn eval(&self, js: &str, world: World, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let world_name = match world {
            World::Main => None,
            World::Isolated => Some(self.inner.opts.name),
        };
        self.inner.webview.evaluate_javascript(js, world_name, None, None::<&gio::Cancellable>, move |r| reply(convert(r)));
    }

    /// The webview this bridge is installed on.
    pub fn webview(&self) -> &WebView {
        &self.inner.webview
    }
}

use glib::prelude::ToVariant;
use webkit2gtk::gio;

/// Function body for `call`; `m` (method) and `a` (JSON arguments) come from the argument dictionary.
const CALL_BODY: &str = "const b=globalThis.__pwwvBridge;if(!b)return \"\\u0001pwwv:missing\";\
const r=await b.call(m,JSON.parse(a));return r===undefined?\"null\":JSON.stringify(r);";

fn convert(r: Result<javascriptcore::Value, glib::Error>) -> Result<String, BridgeError> {
    match r {
        Ok(v) => {
            if v.is_undefined() || v.is_null() {
                Ok("null".into())
            } else {
                Ok(v.to_str().to_string())
            }
        }
        Err(e) => {
            let msg = e.message().to_string();
            if msg.contains("destroyed") || msg.contains("unload") || msg.contains("navigat") || msg.contains("Load request cancelled") {
                Err(BridgeError::Navigated)
            } else if msg.contains("no longer reachable") {
                // WebKit collected the returned promise: nothing referenced its resolve function.
                Err(BridgeError::Script("the returned promise was garbage-collected before it settled, so it can never resolve".into()))
            } else if e.matches(webkit2gtk::JavascriptError::ScriptFailed) {
                Err(BridgeError::Script(msg))
            } else {
                Err(BridgeError::Webview(msg))
            }
        }
    }
}

fn register(ucm: &UserContentManager, inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    ucm.register_script_message_handler_in_world(inner.opts.name, inner.opts.name);
    ucm.connect_script_message_received(Some(inner.opts.name), move |_, msg| {
        let Some(inner) = weak.upgrade() else { return };
        let Some(s) = msg.js_value().map(|v| v.to_str().to_string()) else { return };
        if let Some(h) = inner.on_event.borrow().as_ref()
            && let Some(parts) = crate::decode_events(&s)
        {
            for p in parts {
                h(p);
            }
        }
    });
}
