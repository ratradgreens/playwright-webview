# Troubleshooting

## Nothing is printed when the app starts

- Check that `PLAYWRIGHT_WEBVIEW=1` is set in the app's environment.
- Check that the app was built with the `automation` feature (through your own feature such as `e2e`).
- Check that `attach` is called after the webview is created and on the UI thread.

## "Playwright version mismatch" or HTTP 428

The client's Playwright version differs from the one the agent speaks. Install the pinned version:

```sh
npm i -D @playwright/test@1.65.1
```

See [Compatibility](compatibility.md).

## HTTP 401

The URL does not contain the current token. The token changes every time the app starts; read the
endpoint again.

## HTTP 409

Another client is connected. Close it, or start a second app instance.

## "not supported on this webview"

The command needs a feature the webview does not have, such as a second page or network interception.
See [Platform support](platform-support.md).

## The native addon is not found

Run `npx playwright-webview doctor` to see where it looked, then either install the platform package
or run `npx playwright-webview build`.

## Seeing what happens

Set `PLAYWRIGHT_WEBVIEW_DEBUG=1` for the app. Every protocol message and bridge call is printed to
stderr, along with the time `attach` took.

## Compile error "refused in release builds"

`automation` is on in a release build. Use a debug build for tests, or add `allow-release-builds` for
a build that is never shipped.
