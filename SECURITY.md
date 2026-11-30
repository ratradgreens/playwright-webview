# Security

playwright-webview opens a local remote-control server inside an app. It is meant for debug and test
builds only.

## Protections

- The `automation` cargo feature is off by default, and release builds with it fail to compile
  unless `allow-release-builds` is also enabled.
- The server starts only when `PLAYWRIGHT_WEBVIEW=1` is set.
- It listens on `127.0.0.1` only, never on other interfaces.
- The endpoint path is a random 128-bit token; connections without it get HTTP 401.
- One client at a time.

## What it does not protect against

Any local process that can read the app's stdout, the endpoint file or its environment can connect
and run JavaScript in the webview. Do not ship builds with `automation` to users.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting on this repository (Security tab, "Report a
vulnerability"). Please do not open a public issue. You will get an answer within 7 days.
