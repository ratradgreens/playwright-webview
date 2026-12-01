# Scripts

Every script prints its usage with `--help` and can be run from any directory. Shared helpers are in
`lib/common.sh`; Node helpers used by the scripts are in `lib/`.

| Script | What it does |
| --- | --- |
| `bench.sh` | Benchmarks: `micro` (default) runs the criterion benches of the agent's message handling against the saved baseline; `agent [n]` measures time per protocol command in a release build (the 1 ms p50 budget). |
| `bloat.sh` | Shows what the agent adds to a binary: the largest crates and functions (cargo bloat) and the generic functions that expand into the most LLVM IR (cargo llvm-lines). |
| `bootstrap-publish.sh` | One-time first publish of 0.1.0 of every package, so trusted publishing can be configured for each. |
| `budget.sh` | Measures every budget in budgets.json, prints a table, and fails when a limit is exceeded or a size grows more than 10% over budgets.baseline.json; `--update-baseline` records the current values. |
| `check.sh` | What CI runs on Linux: format, clippy, every test suite, the support table check, the release-build gate, the budgets and the package contents. `--quick` stops before the parts that start an app or build in release mode. |
| `clean.sh` | Removes build output. |
| `clients-smoke.sh` | Runs the same short script with the JavaScript, Python and Rust Playwright clients against examples/wry-minimal, each against a fresh app instance. |
| `compare.sh` | Compares stock Playwright, with the browsers it downloads, against playwright-webview on the same page and workload: disk size, time to the first command, time per command, memory, processes and idle CPU. |
| `conformance.sh` | Runs the end-to-end specs and updates this platform's column of docs/platform-support.md from the results. |
| `dev.sh` | Watch mode: on every change under crates/, injected/src/ or examples/wry-minimal/ it rebuilds the in-page script and the example and restarts it; `--test` reruns the e2e specs instead. |
| `dev-container.sh` | A distrobox with everything needed to build and test on Linux, for hosts where system packages are not installed directly (Fedora atomic): `create`, `enter`, `run`, `status`, `rm`. |
| `doctor.sh` | Reports whether this machine can build and test playwright-webview, with a fix for each problem. |
| `gen-protocol.sh` | Regenerate Rust protocol types from the pinned Playwright spec. |
| `hooks.sh` | Uses the hooks in scripts/hooks for this clone: pre-commit (format, clippy on changed crates, wording) and pre-push (check.sh; `SKIP_CHECK=1` skips it once). |
| `pack-check.sh` | Builds the npm package, packs it and checks its contents and size against budgets.json. |
| `profile.sh` | Records a CPU profile of a scenario (`commands`, `attach` or `soak`) driving the example app, with samply. |
| `release-dry-run.sh` | Runs the publish steps of release.yml locally with --dry-run: version check, host addon build, platform packages, main package and crates. |
| `release.sh` | Prepares a release: sets the version everywhere, moves the CHANGELOG Unreleased section, runs the checks, commits and tags. |
| `run-example.sh` | Builds and starts an example app with the agent on and prints its endpoint. |
| `self-build.sh` | Checks the path a user takes on a platform with no prebuilt addon: install the packed npm package without any platform package, build the addon with `npx playwright-webview build`, and drive a page. |
| `setup.sh` | First-time setup, safe to run again: system packages (asks first), Rust components, Node and npm packages, optional cargo tools, git hooks. On Fedora atomic hosts it creates the dev container instead. |
| `site-dev.sh` | Runs the documentation site locally at http://localhost:5173/playwright-webview/. |
| `soak.sh` | Long run against one app instance. |
| `test.sh` | Runs one test suite, or all of them. |
| `update-playwright.sh` | Moves the pinned Playwright version: fetches the spec, regenerates types, updates pins and docs. |
| `vm/vm-box.sh` | A distrobox with quickemu, quickget and an SSH client, for hosts without a quickemu package (Fedora atomic such as Bluefin); the VM scripts use it on their own. |
| `vm/create-vms.sh` | Downloads and creates the macOS and Windows test VMs with quickget, in VM_DIR (default ~/vms). |
| `vm/provision-macos.sh` | Installs the build tools in the macOS VM over SSH: Command Line Tools, Homebrew, Node 22, Rust. |
| `vm/provision-windows.sh` | Installs the build tools in the Windows VM over SSH: Git (whose bash becomes the SSH shell), Rust, Node LTS and the MSVC build tools. |
| `vm/start-vm.sh` | Starts a test VM headless (SHOW=1 opens a window) with SSH forwarded to 127.0.0.1. |
| `vm/stop-vm.sh` | Stops a test VM: a clean shutdown over SSH, or quickemu --kill with --force. |
| `vm/test-in-vm.sh` | Copies this checkout into a running VM (without target/, node_modules/ and .git/) and runs a test suite there over SSH. The copy goes to ~/pwwv in the VM and is replaced on each run. |

Git hooks in `hooks/` are turned on with `hooks.sh`. See [Testing](../docs/testing.md) for the test
suites and [Testing in virtual machines](../docs/testing-vms.md) for `vm/`.
