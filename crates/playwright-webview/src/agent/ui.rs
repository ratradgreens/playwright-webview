//! The UI-thread side: the backend trait every platform implements, and the dispatcher that hops
//! from server threads to the UI thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Completion callback. Always invoked on the UI thread.
pub type Reply<T> = Box<dyn FnOnce(Result<T, String>) + 'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// Modifier bit flags, matching Playwright's order.
pub mod modifiers {
    pub const ALT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const META: u32 = 4;
    pub const SHIFT: u32 = 8;
}

/// A key as the platform layer needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDef {
    /// DOM `key` value, for example `"a"`, `"Enter"`, `"Shift"`.
    pub key: String,
    /// Text the key inserts, if any.
    pub text: Option<String>,
    /// Bit from [`modifiers`] when the key itself is a modifier.
    pub modifier: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    MouseMove { x: f64, y: f64, modifiers: u32 },
    MouseDown { x: f64, y: f64, button: MouseButton, click_count: u32, modifiers: u32 },
    MouseUp { x: f64, y: f64, button: MouseButton, click_count: u32, modifiers: u32 },
    Wheel { x: f64, y: f64, dx: f64, dy: f64, modifiers: u32 },
    KeyDown { key: KeyDef, modifiers: u32 },
    KeyUp { key: KeyDef, modifiers: u32 },
}

/// A cookie in the webview's store, in Playwright's `NetworkCookie` shape. `domain` starts with a dot
/// for domain cookies and has none for host-only ones; `expires` is Unix seconds, or -1 for a session
/// cookie; `same_site` is `"Strict"`, `"Lax"` or `"None"`.
#[derive(Debug, Clone, PartialEq)]
pub struct NetCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: &'static str,
}

/// Events the backend reports to the agent, on the UI thread.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    /// A new document was committed for the main frame.
    Committed {
        url: String,
    },
    DomContentLoaded,
    Load,
    /// A navigation failed before commit.
    NavigationFailed {
        url: String,
        error: String,
    },
    /// A raw JSON event from the page (console, page errors).
    Page(String),
    Dialog {
        kind: &'static str,
        message: String,
        default_value: String,
    },
    Closed,
    Crashed,
    /// A child frame has a new document (`state` "attached"), or its document reached
    /// "dcl" / "load". `key` is stable for the frame's life; `parent` is "m" for the main frame.
    Frame {
        key: String,
        parent: String,
        url: String,
        name: String,
        state: String,
    },
    /// A child frame's element left its parent document.
    FrameDetached {
        key: String,
    },
}

/// What every platform backend provides. All methods run on the UI thread.
pub trait Backend {
    /// Calls a handler of the in-page script (isolated world) with JSON arguments.
    fn call(&self, method: &str, args_json: &str, reply: Reply<String>);
    /// Runs an async function body in the page's main world; the result is converted to a string.
    fn eval_main(&self, body: String, reply: Reply<String>);
    /// Like `eval_main`; the body reads `args_json` as the string variable `__pwwvArgs`. Backends that
    /// can pass arguments separately keep the body's source the same across calls.
    fn eval_main_args(&self, body: String, args_json: String, reply: Reply<String>) {
        let mut s = String::from("const __pwwvArgs=");
        s.push_str(&serde_json::Value::String(args_json).to_string());
        s.push(';');
        s.push_str(&body);
        self.eval_main(s, reply);
    }
    fn navigate(&self, url: &str);
    fn reload(&self);
    /// Goes back (-1) or forward (1). Returns false when there is no entry.
    fn history(&self, delta: i32) -> bool;
    /// Captures the viewport (or the full page) as PNG bytes.
    fn screenshot(&self, full_page: bool, clip: Option<[f64; 4]>, reply: Reply<Vec<u8>>);
    fn input(&self, ev: InputEvent);
    fn viewport(&self) -> (i32, i32);
    /// Whether the main frame has a load in progress.
    fn is_loading(&self) -> bool;
    fn set_viewport(&self, width: i32, height: i32);
    /// Adds a script that runs at document start in every new document of the main frame.
    fn add_init_script(&self, id: u64, source: &str);
    /// Removes a script added with `add_init_script`. Documents already loaded keep its effects.
    fn remove_init_script(&self, id: u64);
    /// Answers the open JavaScript dialog.
    fn answer_dialog(&self, accept: bool, prompt_text: Option<String>);
    fn close(&self);
    /// Shows this webview above the app's other webviews, when the app arranges them.
    fn bring_to_front(&self) {}
    /// Calls a handler of the in-page script in a child frame (key from [`BackendEvent::Frame`]).
    fn frame_call(&self, frame: &str, method: &str, args_json: &str, reply: Reply<String>) {
        let _ = (frame, method, args_json);
        reply(Err(NO_FRAMES.into()))
    }
    /// Runs an async function body in a child frame's main world; the body reads `__pwwvArgs`.
    fn frame_eval(&self, frame: &str, body: String, args_json: String, reply: Reply<String>) {
        let _ = (frame, body, args_json);
        reply(Err(NO_FRAMES.into()))
    }
    /// Position of child frame `child`'s content box in the viewport of its parent frame `parent`, as
    /// JSON `{"x":..,"y":..}`, or `null` when its element is not in the document.
    fn frame_origin(&self, parent: &str, child: &str, reply: Reply<String>) {
        let _ = (parent, child);
        reply(Err(NO_FRAMES.into()))
    }
    /// Cookies of the webview's store that a request to any of `urls` would send; every cookie when
    /// `urls` is empty. All pages of an app share one store.
    fn cookies(&self, urls: Vec<String>, reply: Reply<Vec<NetCookie>>) {
        let _ = urls;
        reply(Err(NO_COOKIES.into()))
    }
    /// Adds or replaces cookies (matched by name, domain and path).
    fn add_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        let _ = cookies;
        reply(Err(NO_COOKIES.into()))
    }
    /// Removes these cookies (matched by name, domain and path).
    fn delete_cookies(&self, cookies: Vec<NetCookie>, reply: Reply<()>) {
        let _ = cookies;
        reply(Err(NO_COOKIES.into()))
    }
    /// Removes every cookie.
    fn clear_cookies(&self, reply: Reply<()>) {
        reply(Err(NO_COOKIES.into()))
    }
}

const NO_FRAMES: &str = "child frames are not available for this webview yet";
const NO_COOKIES: &str = "cookies are not available for this webview yet";

thread_local! {
    /// Backends of the pages whose webviews live on this (UI) thread, by page id.
    static BACKENDS: RefCell<HashMap<u64, Rc<dyn Backend>>> = RefCell::new(HashMap::new());
    /// Page id being installed by `Core::add_page`; `set_backend` registers under it.
    pub(crate) static INSTALLING: Cell<u64> = const { Cell::new(0) };
    /// Time this (server) thread spent waiting for the UI thread and the webview, for overhead timing.
    static WAITED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Returns and resets the time the current thread spent in [`Ui::call`].
pub fn take_waited() -> Duration {
    WAITED.with(|w| w.replace(Duration::ZERO))
}

/// Installs the backend of the page being added (call it from the `install` closure of `Core::add_page`).
pub fn set_backend(b: Rc<dyn Backend>) {
    let id = INSTALLING.with(|c| c.get());
    BACKENDS.with(|cell| cell.borrow_mut().insert(id, b));
}

/// Forgets a closed page's backend. Must run on the UI thread that owns it; other threads do nothing.
pub fn remove_backend(id: u64) {
    BACKENDS.with(|cell| cell.borrow_mut().remove(&id));
}

/// A unit of work for the UI thread.
pub type Task = Box<dyn FnOnce() + Send>;

/// Posts closures to the UI thread.
pub struct Ui {
    invoke: Box<dyn Fn(Task) + Send + Sync>,
    /// The page whose backend this dispatcher reaches (set by `Core::add_page`).
    pub page: u64,
}

#[derive(Debug)]
pub enum CallError {
    Timeout,
    Failed(String),
    Gone,
}

impl Ui {
    pub fn new(invoke: impl Fn(Box<dyn FnOnce() + Send>) + Send + Sync + 'static) -> Ui {
        Ui { invoke: Box::new(invoke), page: 0 }
    }

    /// Runs `f` on the UI thread with the backend. Does not wait.
    pub fn run(&self, f: impl FnOnce(&dyn Backend) + Send + 'static) {
        let page = self.page;
        (self.invoke)(Box::new(move || {
            let b = BACKENDS.with(|cell| cell.borrow().get(&page).cloned());
            if let Some(b) = b {
                f(&*b);
            }
        }));
    }

    /// Runs an async backend operation on the UI thread and waits for its reply.
    pub fn call<T: Send + 'static>(
        &self,
        deadline: Option<Instant>,
        f: impl FnOnce(&dyn Backend, Reply<T>) + Send + 'static,
    ) -> Result<T, CallError> {
        let (tx, rx) = mpsc::sync_channel(1);
        let started = Instant::now();
        self.run(move |b| {
            f(
                b,
                Box::new(move |r| {
                    let _ = tx.send(r);
                }),
            )
        });
        let r = match deadline {
            Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())).map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => CallError::Timeout,
                mpsc::RecvTimeoutError::Disconnected => CallError::Gone,
            })?,
            None => rx.recv().map_err(|_| CallError::Gone)?,
        };
        WAITED.with(|w| w.set(w.get() + started.elapsed()));
        r.map_err(CallError::Failed)
    }

    /// Runs a synchronous getter on the UI thread and waits for it.
    pub fn get<T: Send + 'static>(&self, f: impl FnOnce(&dyn Backend) -> T + Send + 'static) -> Result<T, CallError> {
        self.call(None, move |b, reply: Reply<T>| reply(Ok(f(b))))
    }
}
