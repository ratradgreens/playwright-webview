# Client smoke tests

The same short script in three Playwright clients, to check that any Playwright 1.65 client can drive an app.
Each one connects to the endpoint in `PLAYWRIGHT_WEBVIEW_ENDPOINT`, clicks a button found by role, checks its
text, evaluates an expression and takes a screenshot.

Run all three against `examples/wry-minimal` with `scripts/clients-smoke.sh`.

| Client | File | Package |
| --- | --- | --- |
| JavaScript | `smoke.mjs` | `@playwright/test` from the repository root |
| Python | `smoke.py` | `playwright==1.65.1` from PyPI |
| Rust | `rust/` | `playwright-rs` 0.21.1 (bundles the 1.65.1 driver) |
