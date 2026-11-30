# How we work

## Phases

| Phase | Scope | Release |
| --- | --- | --- |
| 1 | Linux, WebKitGTK and wry: the agent, the npm package, the test fixture, budgets in CI. | 0.2.0 |
| 2 | Windows, WebView2. | 0.3.0 |
| 3 | macOS, WKWebView. | 0.4.0 |
| 4 | Android WebView. | 0.5.0 |
| 5 | iOS, WKWebView. | 0.6.0 |

A phase is done when `scripts/check.sh` and `scripts/test.sh all` pass, CI is green on Linux, Windows
and macOS, and every budget below is met.

## Budgets

| Metric | Budget | Checked by |
| --- | --- | --- |
| Added to a stripped release binary, `automation` on | 1.5 MB | `scripts/budget.sh` |
| Added with `automation` off | 0 bytes | `scripts/budget.sh` (symbol sizes of a probe binary) |
| In-page script | 40 KB minified, 15 KB gzip | `scripts/budget.sh` |
| `attach()` to endpoint ready | 30 ms | `scripts/budget.sh` |
| Idle CPU | 0, no polling timers | code review; the agent blocks on sockets and channels |
| Protocol overhead per command | 1 ms p50 | `scripts/budget.sh` |
| npm main package tarball | 100 KB | `scripts/pack-check.sh` |

The limits live in `budgets.json`. CI fails when one is exceeded. Raising a limit needs a reason in
the pull request.

## How we test

- Unit tests in each crate (`cargo test --workspace`) and the npm package (`node --test`).
- End-to-end tests in `examples/e2e`: a small wry app runs under Xvfb and the official Playwright test
  runner drives it, including the Phase 1 acceptance test unmodified.
- A compile-fail test that a release build with `automation` and without `allow-release-builds` is
  refused.
- macOS and Windows checks in quickemu virtual machines on a Linux host
  ([Testing in virtual machines](testing-vms.md)).
- Details for each suite: [Testing](testing.md).

## Releases

Releases are cut from tags `v*`. The release workflow checks that the tag matches every version in
the repository, builds the native addon for each platform, publishes to npm and crates.io with trusted
publishing (short-lived OIDC tokens, no stored secrets), and attaches the addons and `SHA256SUMS` to a
GitHub release. npm packages carry provenance. See [Publishing](publishing.md).

## Code adapted from Playwright

Some parts follow Playwright's own code: the protocol definitions in `third_party/playwright/spec`,
and the selector and accessibility logic of the in-page script, which is a smaller rewrite.
Adapted files keep Microsoft's copyright line and add "Modified by playwright-webview contributors".
`NOTICE` lists them. Playwright is Apache-2.0, like this project.

## Proposing changes

Open an issue first for anything larger than a fix. Pull requests use conventional commit messages,
add a line to `CHANGELOG.md`, and pass `scripts/check.sh`. `CONTRIBUTING.md` has the details,
including how to add a protocol method and how to move to a new Playwright version.
