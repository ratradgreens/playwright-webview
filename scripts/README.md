# Scripts

Every script prints its usage with `--help` and can be run from any directory. Shared helpers are in
`lib/common.sh`; Node helpers used by the scripts are in `lib/`.

| Script | What it does |
| --- | --- |
| `bench.sh` | Measures the agent's own time per protocol command in a release build (the 1 ms p50 budget). |
| `bloat.sh` | Shows what the agent adds to a binary: the largest crates and functions (cargo bloat) and the generic functions that expand into the most LLVM IR (cargo llvm-lines). |
| `bootstrap-publish.sh` | One-time first publish of 0.1.0 of every package, so trusted publishing can be configured for each. |
| `budget.sh` | Measures the size and speed budgets from budgets.json and fails when one is exceeded. |
| `check.sh` | Fast checks before a push: format, lint, unit tests, in-page script build and size, docs wording. |
| `clean.sh` | Removes build output. |
| `clients-smoke.sh` | Runs the same short script with the JavaScript, Python and Rust Playwright clients against examples/wry-minimal, each against a fresh app instance. |
| `conformance.sh` | Runs the end-to-end specs and updates this platform's column of docs/platform-support.md from the results. |
| `dev.sh` | Rebuilds the injected script and the example on change and reruns the e2e specs. |
| `doctor.sh` | Reports whether this machine can build and test playwright-webview, with a fix for each problem. |
| `gen-protocol.sh` | Regenerate Rust protocol types from the pinned Playwright spec. |
| `hooks.sh` | Uses the hooks in scripts/hooks for this clone: pre-commit (format, wording) and pre-push (check.sh). |
| `pack-check.sh` | Builds the npm package, packs it and checks its contents and size against budgets.json. |
| `profile.sh` | Records a CPU profile while the command-overhead workload drives the example app, with samply. |
| `release-dry-run.sh` | Runs the publish steps of release.yml locally with --dry-run: version check, host addon build, platform packages, main package and crates. |
| `release.sh` | Prepares a release: sets the version everywhere, moves the CHANGELOG Unreleased section, runs the checks, commits and tags. |
| `run-example.sh` | Builds and starts an example app with the agent on and prints its endpoint. |
| `self-build.sh` | Checks the path a user takes on a platform with no prebuilt addon: install the packed npm package without any platform package, build the addon with `npx playwright-webview build`, and drive a page. |
| `setup.sh` | Installs what a contributor needs: system packages (asks first), Rust components, npm packages. |
| `site-dev.sh` | Runs the documentation site locally at http://localhost:5173/playwright-webview/. |
| `soak.sh` | Long run against one app instance. |
| `test.sh` | Runs one test suite, or all of them. |
| `update-playwright.sh` | Moves the pinned Playwright version: fetches the spec, regenerates types, updates pins and docs. |
| `vm/create-vms.sh` | Downloads and creates the macOS and Windows test VMs with quickget, in VM_DIR (default ~/vms). |
| `vm/provision-macos.sh` | Installs the build tools in the macOS VM over SSH: Command Line Tools, Homebrew, Node 22, Rust. |
| `vm/provision-windows.sh` | Installs the build tools in the Windows VM over SSH: Git (whose bash becomes the SSH shell), Rust, Node LTS and the MSVC build tools. |
| `vm/start-vm.sh` | Starts a test VM headless (SHOW=1 opens a window) with SSH forwarded to 127.0.0.1. |
| `vm/stop-vm.sh` | Stops a test VM: a clean shutdown over SSH, or quickemu --kill with --force. |
| `vm/test-in-vm.sh` | Copies this checkout into a running VM (without target/, node_modules/ and .git/) and runs a test suite there over SSH. The copy goes to ~/pwwv in the VM and is replaced on each run. |

Git hooks in `hooks/` are turned on with `hooks.sh`. See [Testing](../docs/testing.md) for the test
suites and [Testing in virtual machines](../docs/testing-vms.md) for `vm/`.
