# Testing

Every suite has one entry point, `scripts/test.sh <suite>`, which builds what it needs first.

| Suite | What it runs | Where it runs in CI |
| --- | --- | --- |
| `unit` | `cargo test --workspace` | `ci.yml`, every OS |
| `injected` | In-page script: parsing and text matching in vitest; selector engine, visibility and accessibility in the real webview (`injected/test/dom`) | `ci.yml` |
| `node` | Tests of the npm package (`node --test`) | `ci.yml`, every OS |
| `e2e` (default) | Every spec in `examples/e2e/tests` against `examples/wry-minimal` | `ci.yml` (through `conformance.sh --check`) |
| `conformance`, `failure`, `security` | One spec file each | part of `e2e` |
| `clients` | The same script with the JavaScript, Python and Rust Playwright clients | `nightly.yml` |
| `scripts/self-build.sh` | Packed npm package with no platform package, `npx playwright-webview build`, one click | `self-build.yml` |
| `all` | `unit`, `injected`, `node`, `e2e` | |

Arguments after the suite go to `playwright test`:

```bash
scripts/test.sh e2e -g "drag"
```

On Linux the e2e specs run under Xvfb when there is no display. Each Playwright worker starts one app
and every test in that worker shares it (see [Test fixture](test-fixture.md)).

## Measurements

| Script | Checks |
| --- | --- |
| `scripts/budget.sh` | Binary size, in-page script size, attach time, idle CPU and per-command overhead against the limits in `budgets.json` and the last values in `budgets.baseline.json` (`--update-baseline` after a deliberate change) |
| `scripts/pack-check.sh` | npm tarball contents and size |
| `scripts/soak.sh [minutes]` | One app driven for a long time: no errors, app process growth within `soakRssGrowthMb`, all processes within `soakTotalRssGrowthMb` (`nightly.yml` runs 30 minutes) |
| `scripts/bench.sh` | `micro`: criterion benches of message decoding and encoding against the saved baseline; `agent [n]`: per-command time in a release build |
| `scripts/profile.sh` | A samply CPU profile of the command workload (needs `kernel.perf_event_paranoid` 1 or lower) |
| `scripts/bloat.sh` | What takes space in the binary (cargo-bloat, cargo-llvm-lines) |

## Platform support table

`scripts/conformance.sh` runs the e2e specs and rewrites this platform's column of
[Platform support](platform-support.md) from the results. Each row is backed by named tests in
`scripts/lib/conformance.mjs`; a row with no test keeps what is written by hand. `--check` fails
instead of writing, which is how CI catches a table that no longer matches the tests.

## macOS and Windows on a Linux host

See [Testing in virtual machines](testing-vms.md).

## Git hooks

```bash
scripts/hooks.sh
```

pre-commit checks formatting, runs clippy on the changed crates, checks docs wording, and type-checks
the in-page script when it changed. pre-push runs `scripts/check.sh` (the full run; `--quick` is the
subset without app starts and release builds); `SKIP_CHECK=1 git push` skips it once.
`scripts/hooks.sh --remove` removes them.
