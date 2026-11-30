# Pinned Playwright protocol

`spec/*.yml` is copied unchanged from microsoft/playwright at tag `v1.65.1`
(`packages/protocol/spec/`). In Playwright 1.65 the protocol is split across these files; older
releases kept it in one `packages/protocol/src/protocol.yml`.

It is the input to `scripts/gen-protocol.sh` and is never parsed at build time.
Copyright (c) Microsoft Corporation, Apache-2.0. See `LICENSE` in this folder.

Update with `scripts/update-playwright.sh <version>`.
