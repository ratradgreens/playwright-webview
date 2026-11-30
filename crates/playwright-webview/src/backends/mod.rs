//! Platform backends. Each one implements [`crate::agent::ui::Backend`] and [`crate::Attachable`].

#[cfg(all(target_os = "linux", feature = "webkitgtk"))]
pub mod webkitgtk;

#[cfg(all(feature = "wry", target_os = "linux"))]
impl crate::Attachable for wry::WebView {
    fn __attach(&self) -> Result<crate::Handle, crate::Error> {
        use wry::WebViewExtUnix;
        webkitgtk::attach(&self.webview())
    }
}

#[cfg(all(feature = "wry", not(target_os = "linux")))]
impl crate::Attachable for wry::WebView {
    fn __attach(&self) -> Result<crate::Handle, crate::Error> {
        Err(crate::Error::Unsupported("this platform's wry backend is not supported yet; see docs/platform-support.md"))
    }
}
