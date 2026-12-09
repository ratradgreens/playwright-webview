//! The smallest wry app with playwright-webview attached.
//!
//! Run with `PLAYWRIGHT_WEBVIEW=1 cargo run -p wry-minimal`; it prints the endpoint to connect to.

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

const PAGE: &str =
    "<!doctype html><title>wry-minimal</title><h1>wry-minimal</h1><button onclick=\"this.textContent='clicked'\">go</button>";

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("wry-minimal")
        .with_inner_size(tao::dpi::LogicalSize::new(800.0, 600.0))
        .build(&event_loop)
        .expect("window");
    // A host IPC handler, as Tauri has: each message comes back as `console.error("host ipc: …")`, the
    // way Tauri answers one it cannot parse. Only the page's own `window.ipc.postMessage` calls may reach
    // it (tests/conformance.spec.ts, "host IPC").
    let builder = WebViewBuilder::new().with_html(PAGE).with_ipc_handler(move |req| {
        let _ = proxy.send_event(req.into_body());
    });

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().expect("gtk vbox"))?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window)?;

    #[cfg(feature = "automation")]
    let _agent = playwright_webview::attach(&webview).expect("playwright-webview attach");

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(m) => {
                let m: String = m.chars().take(200).collect();
                let _ = webview.evaluate_script(&format!("console.error({:?})", format!("host ipc: {m}")));
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}
