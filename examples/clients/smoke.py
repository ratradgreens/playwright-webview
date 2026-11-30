"""Python client smoke test. Usage: python smoke.py ws://... (or set PLAYWRIGHT_WEBVIEW_ENDPOINT)"""
import os
import sys
from playwright.sync_api import sync_playwright

with sync_playwright() as p:
    browser = p.webkit.connect(sys.argv[1] if len(sys.argv) > 1 else os.environ["PLAYWRIGHT_WEBVIEW_ENDPOINT"])
    page = browser.contexts[0].pages[0]
    page.goto("data:text/html,<button onclick=\"this.textContent='clicked'\">go</button>")
    page.get_by_role("button", name="go").click()
    text = page.get_by_role("button").text_content()
    total = page.evaluate("() => 1 + 1")
    png = page.screenshot()
    browser.close()
    if text != "clicked" or total != 2 or len(png) < 100:
        raise SystemExit(f"unexpected: {text} {total} {len(png)}")
    print(f"python ok: text={text} evaluate={total} screenshot={len(png)} bytes")
