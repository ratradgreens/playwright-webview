//! WKWebView implementation (macOS): calls run with `callAsyncJavaScript` in a named
//! `WKContentWorld`; events arrive through a script message handler registered in that world, so the
//! shim's `webkit.messageHandlers[name]` is the same as on WebKitGTK.

use crate::{BridgeError, BridgeOptions, World, shim_source};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{NSDictionary, NSError, NSNull, NSNumber, NSObjectProtocol, NSString};
use objc2_web_kit::{WKContentWorld, WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type EventHandler = Box<dyn Fn(&str)>;
type Reply = Box<dyn FnOnce(Result<String, BridgeError>)>;

/// Receives the shim's event batches.
pub struct HandlerIvars {
    on_message: Box<dyn Fn(&str)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PlaywrightWebviewMessageHandler"]
    #[thread_kind = MainThreadOnly]
    #[ivars = HandlerIvars]
    struct MessageHandler;

    unsafe impl NSObjectProtocol for MessageHandler {}

    unsafe impl WKScriptMessageHandler for MessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            if let Some(s) = body.downcast_ref::<NSString>() {
                (self.ivars().on_message)(&s.to_string());
            }
        }
    }
);

impl MessageHandler {
    fn new(mtm: MainThreadMarker, on_message: impl Fn(&str) + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HandlerIvars { on_message: Box::new(on_message) });
        unsafe { msg_send![super(this), init] }
    }
}

/// A bridge installed on one WKWebView. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct Bridge {
    inner: Rc<Inner>,
}

struct Inner {
    webview: Retained<WKWebView>,
    world: Retained<WKContentWorld>,
    page_world: Retained<WKContentWorld>,
    bootstrap: String,
    on_event: Rc<RefCell<Option<EventHandler>>>,
}

impl Bridge {
    /// Installs the bridge on `webview`. Must run on the main thread. Nothing is injected into the
    /// page until the first call.
    pub fn install(webview: &WKWebView, opts: BridgeOptions) -> Bridge {
        let mtm = MainThreadMarker::new().expect("Bridge::install must run on the main thread");
        let name = NSString::from_str(opts.name);
        let world = unsafe { WKContentWorld::worldWithName(&name, mtm) };
        let page_world = unsafe { WKContentWorld::pageWorld(mtm) };
        let on_event: Rc<RefCell<Option<EventHandler>>> = Rc::new(RefCell::new(None));
        let events = on_event.clone();
        let handler = MessageHandler::new(mtm, move |s| {
            if let Some(h) = events.borrow().as_ref()
                && let Some(parts) = crate::decode_events(s)
            {
                for p in parts {
                    h(p);
                }
            }
        });
        unsafe {
            webview.configuration().userContentController().addScriptMessageHandler_contentWorld_name(
                ProtocolObject::from_ref(&*handler),
                &world,
                &name,
            );
        }
        let bootstrap = format!("{}\n{}", shim_source(opts.name), opts.payload);
        Bridge { inner: Rc::new(Inner { webview: webview.retain(), world, page_world, bootstrap, on_event }) }
    }

    /// Sets the handler for page-to-host events. Each event's raw JSON is passed separately.
    pub fn on_event(&self, handler: impl Fn(&str) + 'static) {
        *self.inner.on_event.borrow_mut() = Some(Box::new(handler));
    }

    /// Calls `method` in the page with JSON arguments. The reply is the JSON the page handler returned.
    pub fn call(&self, method: &str, args_json: &str, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let args = [("m", method), ("a", if args_json.is_empty() { "null" } else { args_json })];
        let this = self.clone();
        let (m, a) = (method.to_string(), args[1].1.to_string());
        self.run(
            World::Isolated,
            CALL_BODY,
            &args,
            Box::new(move |r| match r {
                Ok(s) if s == "\u{1}pwwv:missing" => {
                    let again = this.clone();
                    this.eval(&this.inner.bootstrap.clone(), World::Isolated, move |r| match r {
                        Ok(_) => again.run(
                            World::Isolated,
                            CALL_BODY,
                            &[("m", &m), ("a", &a)],
                            Box::new(move |r| {
                                reply(r.and_then(|s| if s == "\u{1}pwwv:missing" { Err(BridgeError::Navigated) } else { Ok(s) }))
                            }),
                        ),
                        Err(e) => reply(Err(e)),
                    });
                }
                other => reply(other),
            }),
        );
    }

    /// Runs an async function body (it may `await` and `return`) in the given world and returns its
    /// result converted to a string.
    pub fn run_async(&self, world: World, body: String, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        self.run(world, &body, &[], Box::new(reply));
    }

    /// Like `run_async`, with string arguments that the body reads as variables of the same names.
    pub fn run_async_with_args(
        &self,
        world: World,
        body: &str,
        args: &[(&str, &str)],
        reply: impl FnOnce(Result<String, BridgeError>) + 'static,
    ) {
        self.run(world, body, args, Box::new(reply));
    }

    /// Evaluates a script (not a function body) in the given world.
    pub fn eval(&self, js: &str, world: World, reply: impl FnOnce(Result<String, BridgeError>) + 'static) {
        let block = completion(Box::new(reply));
        unsafe {
            self.inner.webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(js),
                None,
                self.world(world),
                Some(&block),
            );
        }
    }

    /// Registers a message handler named `name` in `world`; `f` receives each posted string.
    pub fn add_handler(&self, world: World, name: &str, f: impl Fn(&str) + 'static) {
        let mtm = MainThreadMarker::new().expect("Bridge::add_handler must run on the main thread");
        let handler = MessageHandler::new(mtm, f);
        unsafe {
            self.inner.webview.configuration().userContentController().addScriptMessageHandler_contentWorld_name(
                ProtocolObject::from_ref(&*handler),
                self.world(world),
                &NSString::from_str(name),
            );
        }
    }

    /// The webview this bridge is installed on.
    pub fn webview(&self) -> &WKWebView {
        &self.inner.webview
    }

    fn world(&self, world: World) -> &WKContentWorld {
        match world {
            World::Main => &self.inner.page_world,
            World::Isolated => &self.inner.world,
        }
    }

    fn run(&self, world: World, body: &str, args: &[(&str, &str)], reply: Reply) {
        let keys: Vec<Retained<NSString>> = args.iter().map(|(k, _)| NSString::from_str(k)).collect();
        let values: Vec<Retained<AnyObject>> =
            args.iter().map(|(_, v)| Retained::into_super(Retained::into_super(NSString::from_str(v)))).collect();
        let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
        let dict = NSDictionary::from_retained_objects(&key_refs, &values);
        let block = completion(reply);
        unsafe {
            self.inner.webview.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(body),
                Some(&dict),
                None,
                self.world(world),
                Some(&block),
            );
        }
    }
}

/// Function body for `call`; `m` (method) and `a` (JSON arguments) are arguments.
const CALL_BODY: &str = "const b=globalThis.__pwwvBridge;if(!b)return \"\\u0001pwwv:missing\";\
const r=await b.call(m,JSON.parse(a));return r===undefined?\"null\":JSON.stringify(r);";

fn completion(reply: Reply) -> RcBlock<dyn Fn(*mut AnyObject, *mut NSError)> {
    let slot = Cell::new(Some(reply));
    RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        if let Some(reply) = slot.take() {
            reply(unsafe { convert(value.as_ref(), error.as_ref()) });
        }
    })
}

/// WKErrorJavaScriptExceptionOccurred.
const EXCEPTION: isize = 4;
/// WKErrorJavaScriptAsyncFunctionResultUnreachable.
const UNREACHABLE: isize = 7;

fn convert(value: Option<&AnyObject>, error: Option<&NSError>) -> Result<String, BridgeError> {
    if let Some(e) = error {
        let info = e.userInfo();
        let message = info
            .objectForKey(&NSString::from_str("WKJavaScriptExceptionMessage"))
            .and_then(|m| m.downcast::<NSString>().ok())
            .map(|m| m.to_string())
            .unwrap_or_else(|| e.localizedDescription().to_string());
        let lower = message.to_lowercase();
        return Err(if lower.contains("navigat") || lower.contains("frame was removed") || lower.contains("destroyed") {
            BridgeError::Navigated
        } else if e.code() == UNREACHABLE {
            BridgeError::Script("the returned promise was garbage-collected before it settled, so it can never resolve".into())
        } else if e.code() == EXCEPTION {
            BridgeError::Script(message)
        } else {
            BridgeError::Webview(message)
        });
    }
    let Some(v) = value else { return Ok("null".into()) };
    if let Some(s) = v.downcast_ref::<NSString>() {
        Ok(s.to_string())
    } else if v.downcast_ref::<NSNull>().is_some() {
        Ok("null".into())
    } else if let Some(n) = v.downcast_ref::<NSNumber>() {
        Ok(n.stringValue().to_string())
    } else {
        let d: Retained<NSString> = unsafe { msg_send![v, description] };
        Ok(d.to_string())
    }
}
