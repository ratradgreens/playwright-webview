# Contributing

## Set up

```bash
scripts/setup.sh
```

It installs the system packages (it asks first), the Rust components, Node packages, the profiling
and coverage tools (it asks first) and the git hooks. Linux needs the WebKitGTK 4.1 development files,
Xvfb and Node.js 20 or newer (CI uses 24). `scripts/doctor.sh` reports anything still missing.

On Fedora atomic hosts (Bluefin, Silverblue) system packages go in a distrobox instead, which
`setup.sh` creates for you:

```bash
scripts/dev-container.sh enter
```

The box shares your home directory, so the checkout and `~/.cargo` are the same inside and out. It
builds into `target/dev-container`. `scripts/dev-container.sh run <command>` runs one command in it.

## Build

| What | Command |
| --- | --- |
| Rust crates and the example app | `cargo build -p wry-minimal` |
| In-page script (`injected/` to `crates/playwright-webview/assets/injected.min.js`) | `npm run build -w injected` |
| npm package | `npm run build -w packages/node` |
| Native addon from source | `npx playwright-webview build` |
| Rebuild on change and restart the example app | `scripts/dev.sh` |

The built `injected.min.js` is committed, because the crate embeds it with `include_str!`. Commit it
together with the source change; `scripts/check.sh` fails when it is out of date.

## Test

`scripts/test.sh <suite>` runs one suite: `unit`, `injected`, `node`, `e2e` (default), `conformance`,
`failure`, `security`, `clients` or `all`. Add `--os macos` or `--os windows` to run it in a quickemu
VM. [Testing](docs/testing.md) describes each suite, and [Testing in virtual machines](docs/testing-vms.md)
the VM workflow.

Before a push:

```bash
scripts/check.sh
```

It runs what CI runs on Linux: formatting, clippy, every test suite, the platform support table check,
the release-build gate, the budgets and the package contents. `scripts/check.sh --quick` skips the
parts that start an app or build in release mode. `scripts/hooks.sh` installs a pre-commit hook
(formatting, clippy on changed crates, docs wording) and a pre-push hook that runs `check.sh`; skip it
once with `SKIP_CHECK=1 git push`.

## Budgets

The limits are in `budgets.json`, and the last measured values in `budgets.baseline.json`.

```bash
scripts/budget.sh
```

It fails when a limit is exceeded or a size grows more than 10% over the baseline; timings that are
slower than the baseline only warn, because they depend on the machine. After a deliberate change, run
`scripts/budget.sh --update-baseline` and explain the change in the pull request. `scripts/bloat.sh`
shows what takes space, `scripts/profile.sh` records a CPU profile, `scripts/bench.sh` runs the
micro-benchmarks against their baseline, and `scripts/soak.sh 30` checks memory over a long run.

## Adding a protocol method

1. Read how Playwright implements it in the pinned version (`third_party/playwright/` has the
   protocol; the Playwright repository at the same tag has the server code). Note anything surprising
   in `docs/architecture.md`.
2. Find its interface in `crates/playwright-webview/src/agent/handlers.rs` (`handle` dispatches on the
   object type) and add the method to the matching function, usually `page::frame`, `page::page` or
   `page::js_handle` in `page.rs`. Unknown methods fall through to `ProtoError::unsupported`, which
   gives the client a clear error.
3. If it needs the page, add an entry to the `handlers` object in `injected/src/index.ts` and call it
   with `c.page("name", args)`. Keep the in-page script within its budget.
4. Add an end-to-end test to `examples/e2e/tests/conformance.spec.ts`, map it to its row in
   `scripts/lib/conformance.mjs`, and run `scripts/conformance.sh` to update
   `docs/platform-support.md`.

## Moving to a new Playwright version

```bash
scripts/update-playwright.sh 1.66.0
```

It fetches the protocol, regenerates `playwright-webview-protocol`, and updates the pins in the npm
package, the examples and the docs. Then run `scripts/check.sh` and `scripts/test.sh clients`, and list
protocol changes in `CHANGELOG.md`.

## Ground rules

- Files adapted from Playwright keep the line `Copyright (c) Microsoft Corporation` and add
  `Modified by playwright-webview contributors`.
- The `automation` feature stays off by default. Release builds with it fail to compile unless
  `allow-release-builds` is set; the server starts only with `PLAYWRIGHT_WEBVIEW=1`, listens on
  `127.0.0.1` only, and requires the random token. Changes to any of this need a maintainer's review
  and an update to `SECURITY.md`.
- New dependencies need an entry in `docs/dependencies.md`.
- Commits follow Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`, `ci:`).
  User-visible changes get a line under `## Unreleased` in `CHANGELOG.md`.
- Plain language in docs: no marketing words, no emoji. `scripts/lib/wording.sh` checks this.

## Pull request checklist

- [ ] `scripts/check.sh` passes
- [ ] Tests cover the change (end-to-end for protocol behaviour)
- [ ] `CHANGELOG.md` has a line under Unreleased, if users can see the change
- [ ] Budgets still pass; a baseline change is explained
- [ ] Docs updated (`docs/platform-support.md` through `scripts/conformance.sh`)
- [ ] Adapted Playwright code keeps its copyright line

## Releases

Releases are made by maintainers only, from tags, by the release workflow. See
[Publishing](docs/publishing.md).

## License

Contributions are licensed under Apache-2.0, the license of this project (inbound = outbound). By
opening a pull request you agree to that.
