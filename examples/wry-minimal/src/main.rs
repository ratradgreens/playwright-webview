//! The smallest wry app with playwright-webview attached.
//!
//! Run with `PLAYWRIGHT_WEBVIEW=1 cargo run -p wry-minimal`; it prints the endpoint to connect to.

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

const PAGE: &str =
    "<!doctype html><title>wry-minimal</title><h1>wry-minimal</h1><button onclick=\"this.textContent='clicked'\">go</button>";

fn main() -> wry::Result<()> {
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("wry-minimal")
        .with_inner_size(tao::dpi::LogicalSize::new(800.0, 600.0))
        .build(&event_loop)
        .expect("window");
    let builder = WebViewBuilder::new().with_html(PAGE);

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
        let _ = &webview;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *flow = ControlFlow::Exit;
        }
    });
}
