# Configuration and environment variables

## Read by the app (Rust agent)

| Variable | Meaning |
| --- | --- |
| `PLAYWRIGHT_WEBVIEW` | Must be `1` for the agent to start. Any other value, or unset, leaves it off. |
| `PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE` | Also write the endpoint line to this file. Useful when stdout is not available. |
| `PLAYWRIGHT_WEBVIEW_PORT` | Fixed port instead of a random free one. |
| `PLAYWRIGHT_WEBVIEW_DEBUG` | `1` prints every protocol message and bridge call to stderr. |

## Read by the Node package

| Variable | Meaning |
| --- | --- |
| `PLAYWRIGHT_WEBVIEW_APP` | Default for the fixture's `appExecutable`. |
| `PLAYWRIGHT_WEBVIEW_NATIVE` | Path to a native addon file to load instead of searching. |

## Output

The agent prints one line to stdout when it starts:

```
PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN
```

The token is 128 random bits, new for each start. The endpoint file, when set, contains the same line.
