//! Rust client smoke test. Usage: cargo run --release -- ws://... (or set PLAYWRIGHT_WEBVIEW_ENDPOINT)

use playwright_rs::Playwright;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = match std::env::args().nth(1) {
        Some(e) => e,
        None => std::env::var("PLAYWRIGHT_WEBVIEW_ENDPOINT")?,
    };
    let playwright = Playwright::launch().await?;
    let browser = playwright.webkit().connect(&endpoint, None).await?;
    let page = browser.contexts()[0].pages()[0].clone();
    page.goto("data:text/html,<button onclick=\"this.textContent='clicked'\">go</button>", None).await?;
    page.locator("button").click(None).await?;
    let text = page.locator("button").text_content().await?.unwrap_or_default();
    let sum: i64 = page.evaluate::<(), i64>("() => 1 + 1", None).await?;
    let png = page.screenshot(None).await?;
    browser.close().await?;
    if text != "clicked" || sum != 2 || png.len() < 100 {
        return Err(format!("unexpected: {text} {sum} {}", png.len()).into());
    }
    println!("rust ok: text={text} evaluate={sum} screenshot={} bytes", png.len());
    Ok(())
}
