//! Size probe for the "0 bytes with automation off" budget.

#[cfg(not(feature = "attach"))]
use playwright_webview as _;

fn main() {
    let window = std::env::args().count();
    #[cfg(feature = "attach")]
    let running = playwright_webview::attach(&window).map(|h| h.endpoint().is_some()).unwrap_or(false);
    #[cfg(not(feature = "attach"))]
    let running = false;
    println!("{window} {running}");
}
