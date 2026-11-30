# Security model

The agent gives full control of the app's webview to whoever connects. These rules keep it out of
shipped builds and away from other users and machines.

| Rule | How it is enforced | Test |
| --- | --- | --- |
| Off unless asked for | The `automation` feature is not a default feature. Without it, `attach` is an empty function. | `scripts/budget.sh` checks 0 added bytes. |
| Not in release builds | `compile_error!` when `automation` is on in a release build, unless `allow-release-builds` is set. | `tests/compile-fail` |
| Off at run time unless asked for | The agent starts only when `PLAYWRIGHT_WEBVIEW=1`. | e2e `security.spec.ts` |
| Local only | The listener binds `127.0.0.1`, never `0.0.0.0` or `::`. | e2e `security.spec.ts` |
| Token required | The URL path must match a 128-bit random token, compared in constant time. A wrong token gets HTTP 401. | e2e `security.spec.ts` |
| One client | A second connection gets HTTP 409. | e2e `security.spec.ts` |
| Matching client | A client with another Playwright major.minor gets HTTP 428. | e2e `security.spec.ts` |

## What it does not protect against

- Other processes of the same user can read the endpoint from the app's stdout, the endpoint file, or
  `/proc`, and connect. Treat a machine running a test build as trusted.
- The in-page script runs in an isolated world, but the page can observe its effects (focus, events,
  DOM changes) like it can for any automation.
- `allow-release-builds` turns the build check off. Use it only for builds that are never shipped.

Report vulnerabilities as described in `SECURITY.md` in the repository.
