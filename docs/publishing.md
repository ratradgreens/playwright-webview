# Publishing

Releases go to crates.io and npm from GitHub Actions with trusted publishing: the workflow exchanges
its GitHub OIDC token for a short-lived publish token. No long-lived token is stored in the repository
or in GitHub secrets.

## What is published

| Registry | Package | Contents |
| --- | --- | --- |
| crates.io | `playwright-webview-protocol` | Protocol types |
| crates.io | `playwright-webview-bridge` | Host-to-page bridge |
| crates.io | `playwright-webview` | The agent |
| npm | `playwright-webview` | JavaScript only: `launchApp`, fixture, CLI, addon loader |
| npm | `@ratradgreens/playwright-webview-<platform>` | One prebuilt native addon each |

Platform packages: `linux-x64-gnu`, `linux-arm64-gnu`, `darwin-x64`, `darwin-arm64`,
`win32-x64-msvc`, `win32-arm64-msvc`. The main package lists them as optional dependencies, so npm
installs only the one matching the machine.

## First release (once, by hand)

Both registries need a package to exist before trusted publishing can be configured for it.
`scripts/bootstrap-publish.sh` publishes a real `0.1.0` of every package in dependency order: the
three crates, then the six platform packages, then the main package.

```sh
cargo login            # token from crates.io, used once
npm login              # account that will own the packages
scripts/bootstrap-publish.sh --dry-run
scripts/bootstrap-publish.sh
```

The script refuses to run with uncommitted changes, checks that every version is `0.1.0`, and stops at
the first failure. crates.io publishes are permanent, so the dry run comes first.

After it finishes, revoke the crates.io token.

## Configure trusted publishing

### crates.io

For each of the three crates, on crates.io: Settings, Trusted Publishing, Add:

| Field | Value |
| --- | --- |
| Repository owner | `ratradgreens` |
| Repository name | `playwright-webview` |
| Workflow filename | `release.yml` |
| Environment | `release` |

### npm

npm 11.10 or newer configures all packages in one command each:

```sh
npm i -g npm@latest
for p in playwright-webview \
  @ratradgreens/playwright-webview-linux-x64-gnu @ratradgreens/playwright-webview-linux-arm64-gnu \
  @ratradgreens/playwright-webview-darwin-x64 @ratradgreens/playwright-webview-darwin-arm64 \
  @ratradgreens/playwright-webview-win32-x64-msvc @ratradgreens/playwright-webview-win32-arm64-msvc; do
  npm trust github "$p" --repo ratradgreens/playwright-webview --file release.yml --env release --allow-publish -y
done
```

Then, for each package on npmjs.com, set Publishing access to "Require two-factor authentication and
disallow tokens", so only the workflow can publish.

### GitHub

Create the environment `release` under Settings, Environments, and limit it to tags matching `v*`.

## Every later release

1. Move the `Unreleased` section of `CHANGELOG.md` under the new version.
2. Run `scripts/release.sh 0.2.0`. It sets the version in every `Cargo.toml` and `package.json`,
   runs `scripts/check.sh`, commits and tags `v0.2.0`.
3. Push the tag: `git push origin v0.2.0`.

`release.yml` then:

1. checks that the tag matches every version in the repository;
2. builds the native addon for the six targets;
3. publishes the platform packages, then the main package, to npm with provenance;
4. publishes the three crates to crates.io;
5. creates a GitHub release with the addons, `SHA256SUMS` and the changelog section.

`scripts/release-dry-run.sh` runs steps 1 to 3 locally with `--dry-run`.
