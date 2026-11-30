//! Node addon for the playwright-webview npm package (`playwright-webview/native`).
//!
//! It opens one system webview window on its own UI thread with the automation agent attached, so a
//! Node process can host a webview and drive it with Playwright. The surface is kept small on purpose.

use napi_derive::napi;

/// Options for [`launch`]. `html` wins over `url`.
#[napi(object)]
#[derive(Default)]
pub struct LaunchOptions {
    /// Page to open. Default `about:blank`.
    pub url: Option<String>,
    /// HTML to load instead of a URL.
    pub html: Option<String>,
    /// Window width in pixels. Default 1024.
    pub width: Option<u32>,
    /// Window height in pixels. Default 768.
    pub height: Option<u32>,
    /// Window title. Default `playwright-webview`.
    pub title: Option<String>,
}

/// Opens the webview window and returns the Playwright endpoint. `PLAYWRIGHT_WEBVIEW=1` must be set
/// in the environment (the JavaScript wrapper sets it). Only one window per process.
#[napi]
pub fn launch(options: Option<LaunchOptions>) -> napi::Result<String> {
    imp::launch(options.unwrap_or_default()).map_err(napi::Error::from_reason)
}

/// Closes the window and stops its UI thread. The automation server stops with the process.
#[napi]
pub fn close() {
    imp::close();
}

/// Version of the addon (the crate version).
#[napi]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::LaunchOptions;
    use gtk::prelude::*;
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::Duration;
    use webkit2gtk::WebViewExt;

    static ENDPOINT: Mutex<Option<String>> = Mutex::new(None);

    pub fn launch(o: LaunchOptions) -> Result<String, String> {
        let mut slot = ENDPOINT.lock().unwrap();
        if let Some(e) = slot.as_ref() {
            return Ok(e.clone());
        }
        if std::env::var(playwright_webview::ENV_ENABLE).as_deref() != Ok("1") {
            return Err("PLAYWRIGHT_WEBVIEW=1 is not set; launch() from playwright-webview/native sets it for you".into());
        }
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        std::thread::Builder::new()
            .name("playwright-webview-ui".into())
            .spawn(move || {
                if let Err(e) = gtk::init() {
                    let _ = tx.send(Err(format!("GTK failed to start (is a display available?): {e}")));
                    return;
                }
                let win = gtk::Window::new(gtk::WindowType::Toplevel);
                win.set_title(o.title.as_deref().unwrap_or("playwright-webview"));
                win.set_default_size(o.width.unwrap_or(1024) as i32, o.height.unwrap_or(768) as i32);
                let wv = webkit2gtk::WebView::new();
                win.add(&wv);
                match (&o.html, &o.url) {
                    (Some(html), _) => wv.load_html(html, None),
                    (None, Some(url)) => wv.load_uri(url),
                    (None, None) => wv.load_uri("about:blank"),
                }
                win.connect_delete_event(|_, _| {
                    gtk::main_quit();
                    glib::Propagation::Proceed
                });
                win.show_all();
                let r = playwright_webview::attach(&wv)
                    .map_err(|e| e.to_string())
                    .and_then(|h| h.endpoint().map(str::to_string).ok_or_else(|| "agent did not start".to_string()));
                let ok = r.is_ok();
                let _ = tx.send(r);
                if ok {
                    gtk::main();
                }
            })
            .map_err(|e| e.to_string())?;
        let endpoint = rx.recv_timeout(Duration::from_secs(20)).map_err(|_| "the webview did not start within 20 s".to_string())??;
        *slot = Some(endpoint.clone());
        Ok(endpoint)
    }

    pub fn close() {
        if ENDPOINT.lock().unwrap().is_some() {
            glib::MainContext::default().invoke(gtk::main_quit);
        }
    }

    use gtk::glib;
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::LaunchOptions;

    pub fn launch(_: LaunchOptions) -> Result<String, String> {
        Err(format!("playwright-webview/native is not supported on {} yet; see docs/platform-support.md", std::env::consts::OS))
    }

    pub fn close() {}
}
