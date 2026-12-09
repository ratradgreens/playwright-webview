//! An app that drives its own webviews with Playwright, without Node or a socket.
//!
//! The window holds a controller webview and one page webview. The controller loads
//! `playwright-webview/client` and a scenario script; protocol messages travel over wry's IPC and
//! `evaluate_script`. `context.newPage()` adds another webview to the window.
//!
//! Run: `cargo run -p embedded -- examples/embedded/scenarios/basic.mjs`. The scenario reports
//! `!log <text>` lines and ends with `!done <exit code>`; the process exits with that code.

use playwright_webview::Agent;
use std::borrow::Cow;
use std::sync::mpsc;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::{Request, Response};
use wry::{WebView, WebViewBuilder};

const CLIENT: &str = include_str!("../../../packages/node/client/index.mjs");
const CONTROLLER: &str = r#"<!doctype html><meta charset="utf-8"><title>controller</title><body>controller<script type="module" src="app://localhost/scenario.mjs"></script>"#;
const BLANK: &str = r#"<!doctype html><meta charset="utf-8"><title>blank</title><body><button onclick="this.textContent='clicked'">go</button>"#;

enum UserEvent {
    /// A protocol message for the controller (the client).
    ToClient(String),
    /// `context.newPage()`: create a page webview and answer with its id.
    NewPage(mpsc::Sender<Result<u64, String>>),
    Exit(i32),
}

fn serve(scenario: String) -> impl Fn(wry::WebViewId, Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> + Send + Sync + 'static {
    move |_, req| {
        let (body, ty): (Cow<'static, [u8]>, &str) = match req.uri().path() {
            "/controller.html" => (CONTROLLER.as_bytes().into(), "text/html"),
            "/client.mjs" => (CLIENT.as_bytes().into(), "text/javascript"),
            "/scenario.mjs" => (std::fs::read(&scenario).unwrap_or_default().into(), "text/javascript"),
            "/lib.mjs" => {
                let lib = std::path::Path::new(&scenario).with_file_name("lib.mjs");
                (std::fs::read(lib).unwrap_or_default().into(), "text/javascript")
            }
            _ => (BLANK.as_bytes().into(), "text/html"),
        };
        Response::builder().header("Content-Type", ty).body(body).unwrap()
    }
}

fn main() {
    let scenario = std::env::args().nth(1).expect("usage: embedded <scenario.mjs>");
    let scenario = std::fs::canonicalize(&scenario).expect("scenario file").to_string_lossy().into_owned();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("embedded")
        .with_inner_size(tao::dpi::LogicalSize::new(900.0, 700.0))
        .build(&event_loop)
        .expect("window");
    #[cfg(target_os = "linux")]
    let container = {
        use tao::platform::unix::WindowExtUnix;
        window.default_vbox().expect("gtk vbox").clone()
    };

    let agent = Agent::new();
    let build = move |b: WebViewBuilder| -> WebView {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            b.build_gtk(&container).expect("webview")
        }
        #[cfg(not(target_os = "linux"))]
        b.build(&window).expect("webview")
    };

    let mut pages: Vec<WebView> = vec![build(WebViewBuilder::new().with_custom_protocol("app".into(), serve(scenario.clone())).with_url("app://localhost/blank.html"))];
    agent.add_page(&pages[0]).expect("add page");

    let p = proxy.clone();
    agent.on_new_page(move || {
        let (tx, rx) = mpsc::channel();
        p.send_event(UserEvent::NewPage(tx)).map_err(|_| "event loop closed".to_string())?;
        rx.recv().map_err(|_| "no answer".to_string())?
    });

    let p = proxy.clone();
    let connection = agent.connect(move |m| {
        let _ = p.send_event(UserEvent::ToClient(m));
    }).expect("connect");

    let p = proxy.clone();
    let controller = build(
        WebViewBuilder::new()
            .with_custom_protocol("app".into(), serve(scenario.clone()))
            .with_ipc_handler(move |req: Request<String>| {
                let body = req.into_body();
                if let Some(rest) = body.strip_prefix("!log ") {
                    println!("{rest}");
                } else if let Some(code) = body.strip_prefix("!done ") {
                    let _ = p.send_event(UserEvent::Exit(code.trim().parse().unwrap_or(1)));
                } else {
                    connection.send(&body);
                }
            })
            .with_url("app://localhost/controller.html"),
    );

    let timeout = std::time::Instant::now() + std::time::Duration::from_secs(120);
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(timeout);
        match event {
            Event::UserEvent(UserEvent::ToClient(m)) => {
                // The message is JSON; as a JS expression it is the object itself, passed on as text.
                let _ = controller.evaluate_script(&format!("window.__pwwvRecv && window.__pwwvRecv({})", serde_json_string(&m)));
            }
            Event::UserEvent(UserEvent::NewPage(reply)) => {
                let wv = build(WebViewBuilder::new().with_custom_protocol("app".into(), serve(scenario.clone())).with_url("about:blank"));
                let r = agent.add_page(&wv).map_err(|e| e.to_string());
                pages.push(wv);
                let _ = reply.send(r);
            }
            Event::UserEvent(UserEvent::Exit(code)) => std::process::exit(code),
            Event::NewEvents(tao::event::StartCause::ResumeTimeReached { .. }) => {
                eprintln!("embedded: scenario timed out");
                std::process::exit(124);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

/// A JavaScript string literal for `s`.
fn serde_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
