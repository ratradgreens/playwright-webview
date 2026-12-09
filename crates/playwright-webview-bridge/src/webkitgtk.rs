//! WebKitGTK implementation: script message handler (with reply, see `connect_messages`) for events,
//! async JS functions for calls.

use crate::{BridgeError, BridgeOptions, World, shim_source};
use javascriptcore::ValueExt;
use std::cell::RefCell;
use std::rc::Rc;
use webkit2gtk::WebViewExt;
use webkit2gtk::{UserContentManager, WebView};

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
    connect_messages(ucm, inner.opts.name, Some(inner.opts.name), move |s| {
        let Some(inner) = weak.upgrade() else { return };
        if let Some(h) = inner.on_event.borrow().as_ref()
            && let Some(parts) = crate::decode_events(&s)
        {
            for p in parts {
                h(p);
            }
        }
    });
}

/// Registers script message handler `name` (in `world`, or the page's own world when `None`) and calls
/// `f` with each message's text.
///
/// The handler is registered "with reply" on purpose, so its messages arrive as WebKit's
/// `script-message-with-reply-received` signal. A host can listen to `script-message-received` for
/// every handler name, not only its own: wry (and so every Tauri app) does, and Tauri answers each
/// message it cannot parse with a `console.error` in the page. Plain messages would reach it, and once
/// console messages are reported back through a handler, that is an endless loop. Each message is
/// answered with `null` at once; the page ignores the answer.
pub fn connect_messages(ucm: &UserContentManager, name: &str, world: Option<&str>, f: impl Fn(String) + 'static) {
    use glib::prelude::{ObjectExt, ToValue};
    use glib::translate::ToGlibPtr;
    // Connect before registering, as WebKit's documentation recommends.
    ucm.connect_local(&format!("script-message-with-reply-received::{name}"), false, move |values| {
        let value = values.get(1).and_then(|v| v.get::<javascriptcore::Value>().ok());
        if let (Some(value), Some(reply)) = (&value, values.get(2)) {
            // SAFETY: the signal's third argument is a WebKitScriptMessageReply (boxed), valid during
            // the emission; returning a value once is what the signal expects.
            unsafe {
                let reply = glib::gobject_ffi::g_value_get_boxed(reply.to_glib_none().0) as *mut webkit2gtk::ffi::WebKitScriptMessageReply;
                if let (false, Some(ctx)) = (reply.is_null(), value.context()) {
                    let null = javascriptcore::Value::new_null(&ctx);
                    webkit2gtk::ffi::webkit_script_message_reply_return_value(reply, null.to_glib_none().0);
                }
            }
        }
        if let Some(v) = value {
            f(v.to_str().to_string());
        }
        Some(true.to_value())
    });
    // Through the C function: webkit2gtk 3.0 binds `world_name` as `&str`, 3.1 as `Option<&str>`; null is
    // the page's own world.
    let name = std::ffi::CString::new(name).expect("handler name without NUL");
    let world = world.map(|w| std::ffi::CString::new(w).expect("world name without NUL"));
    // SAFETY: a live manager on its own (main) thread; both strings outlive the call.
    unsafe {
        webkit2gtk::ffi::webkit_user_content_manager_register_script_message_handler_with_reply(
            ucm.to_glib_none().0,
            name.as_ptr(),
            world.as_ref().map_or(std::ptr::null(), |w| w.as_ptr()),
        );
    }
}
