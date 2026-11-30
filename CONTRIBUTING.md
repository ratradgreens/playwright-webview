# Contributing

## Set up

```bash
scripts/setup.sh
```

Linux needs `libwebkit2gtk-4.1-dev`, `xvfb` and Node.js 20 or newer.

## Check before you push

```bash
scripts/check.sh   # format, clippy, unit tests, injected script build and size
scripts/test.sh    # end-to-end tests under Xvfb
```

`scripts/hooks.sh` runs the quick checks on commit and `check.sh` on push. [Testing](docs/testing.md)
lists every suite, and [scripts/README.md](scripts/README.md) every script.

## Ground rules

- Read the Playwright source for behaviour rather than guessing, and record what you learn in
  `docs/architecture.md`.
- Files adapted from Playwright keep the line `Copyright (c) Microsoft Corporation` and add
  `Modified by playwright-webview contributors`.
- New dependencies need an entry in `docs/dependencies.md`.
- Keep the in-page script within 40 KB minified and 15 KB gzip; `injected/build.mjs` enforces it.
- Commits follow Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`).
- Plain language in docs: no marketing words, no emoji.

By contributing you agree that your contribution is licensed under Apache-2.0.
